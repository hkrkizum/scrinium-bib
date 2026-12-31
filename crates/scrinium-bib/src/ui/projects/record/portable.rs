//! Local IDs, file permissions and absolute paths never cross this boundary.
use super::*;
use reference_application::identifiers::{doi as normalized_doi, pmid as normalized_pmid};
use reference_domain::Reference;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{Read, Write},
};

const LIMIT: u64 = 8 * 1024 * 1024;
pub(super) const VERSION: &str = "scrinium-project-2";
const LEGACY: &str = "scrinium-project-1";

#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Style {
    pub(super) id: String,
    pub(super) revision: String,
    pub(super) locale: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Entry {
    pub(super) key: String,
    pub(super) csl: Value,
}

impl Style {
    pub(super) fn valid(&self) -> bool {
        [&self.id, &self.revision, &self.locale]
            .iter()
            .all(|s| s.len() <= 2048 && !s.chars().any(char::is_control))
    }
}

impl Entry {
    pub(super) fn new(key: &str, work: &Reference) -> Outcome<Self> {
        let output = quarto::prepare(std::slice::from_ref(work)).map_err(|_| BAD)?;
        if !output.errors().is_empty() {
            return Err(BAD);
        }
        let data: Vec<Value> = serde_json::from_str(output.json()).map_err(|_| BAD)?;
        let csl = data.into_iter().next().ok_or(BAD)?;
        Ok(Self {
            key: key.to_owned(),
            csl,
        })
    }

    fn valid(&self) -> bool {
        self.key.len() <= 8192
            && quarto::valid_key(&self.key)
            && self.csl["title"]
                .as_str()
                .is_some_and(|v| !v.trim().is_empty() && v.len() <= 16384)
            && self.csl["id"].as_str().is_some_and(quarto::valid_key)
            && ["DOI", "PMID"].iter().all(|k| {
                self.csl.get(k).is_none_or(|v| {
                    v.as_str().is_some_and(|s| {
                        !s.trim().is_empty() && s.len() <= 16384 && !s.chars().any(char::is_control)
                    })
                })
            })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Snapshot {
    pub(super) schema: String,
    pub(super) saved: i64,
    pub(super) name: String,
    pub(super) target: String,
    pub(super) target_sha256: String,
    pub(super) format: store::ProjectFormat,
    pub(super) syntax: Syntax,
    pub(super) style: Style,
    pub(super) entries: Vec<Entry>,
    pub(super) external: Vec<String>,
    #[serde(default)]
    pub(super) evidence: Evidence,
    pub(super) positions: Option<Vec<Position>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Position {
    pub(super) source: String,
    pub(super) line: usize,
    pub(super) ordinal: Option<usize>,
    pub(super) key: String,
    pub(super) page: Option<String>,
}

// Collect every changed site for filtering and page the resulting rows in the UI.
// Count equal occurrences instead of pairing unrelated rows by offset.
fn sites(lines: &mut Vec<String>, sign: &str, items: &[Position], other: &[Position]) {
    let mut counts = HashMap::new();
    for site in other {
        *counts.entry(site).or_insert(0usize) += 1;
    }
    for site in items {
        if let Some(n) = counts.get_mut(site)
            && *n > 0
        {
            *n -= 1;
            continue;
        }
        lines.push(format!(
            "{sign} {}  L{}   @{}  {}",
            site.source,
            site.line,
            site.key,
            site.page.as_deref().unwrap_or_default()
        ));
    }
}

pub(super) fn basename(value: &str) -> bool {
    !matches!(value, "" | "." | "..")
        && !value.contains(['/', '\\', ':'])
        && !value.chars().any(char::is_control)
}

impl Snapshot {
    // Stable across folders when the same chapters are selected in the same order.
    pub(super) fn hide_chapter_names(&mut self) -> Outcome<()> {
        let mut names = HashMap::new();
        for (index, (name, _)) in self.evidence.sources.iter_mut().enumerate() {
            let alias = format!("source-{}", index + 1);
            let previous = std::mem::replace(name, alias.clone());
            if names.insert(previous, alias).is_some() {
                return Err(BAD);
            }
        }
        for row in self.positions.iter_mut().flatten() {
            row.source = names.get(&row.source).ok_or(BAD)?.clone();
        }
        Ok(())
    }

    fn valid(&self) -> bool {
        let mut keys = HashSet::new();
        // A literal legacy token may be retained as an unresolved source
        // observation. Never let it authorize a published key or a binding.
        let missing = self.evidence.missing.iter().collect::<HashSet<_>>();
        let legacy = missing
            .iter()
            .copied()
            .filter(|k| !quarto::valid_key(k))
            .collect::<HashSet<_>>();
        if !legacy.is_empty() {
            let observed = self
                .positions
                .iter()
                .flatten()
                .map(|row| &row.key)
                .collect::<HashSet<_>>();
            if !legacy.is_subset(&observed) {
                return false;
            }
        }
        (self.schema == VERSION || (self.schema == LEGACY && self.evidence == Evidence::default()))
            && self.evidence.valid()
            && basename(&self.target)
            && self.target_sha256.len() == 64
            && self.target_sha256.bytes().all(|c| c.is_ascii_hexdigit())
            && time::OffsetDateTime::from_unix_timestamp(self.saved).is_ok()
            && self.style.valid()
            && self.name.len() <= 400
            && !self.name.chars().any(char::is_control)
            && self.entries.len() + self.external.len() <= crate::ui::papers::MAX_WORKS
            && self.syntax.valid()
            && self
                .external
                .iter()
                .all(|k| quarto::valid_key(k) && keys.insert(k))
            && self.entries.iter().all(|e| {
                (e.valid()
                    || (self.evidence.working
                        && quarto::valid_key(&e.key)
                        && missing.contains(&e.key)
                        && e.csl.is_null()))
                    && keys.insert(&e.key)
            })
            && self.positions.as_ref().is_none_or(|items| {
                items.len() <= 200_000
                    && items.iter().all(|row| {
                        basename(&row.source)
                            && row.line > 0
                            && (quarto::valid_key(&row.key)
                                || (self.evidence.working && missing.contains(&row.key)))
                            && row
                                .page
                                .as_ref()
                                .is_none_or(|p| p.len() <= 1024 && !p.chars().any(char::is_control))
                    })
            })
    }

    pub(super) fn save(&self, path: &Path) -> Outcome<()> {
        if !self.valid() || !json(path) {
            return Err(BAD);
        }
        let bytes = serde_json::to_vec_pretty(self).map_err(|_| BAD)?;
        if bytes.len() as u64 > LIMIT {
            return Err(BAD);
        }
        let mut temp =
            tempfile::NamedTempFile::new_in(path.parent().ok_or(BAD)?).map_err(|_| WRITE)?;
        temp.write_all(&bytes).map_err(|_| WRITE)?;
        temp.as_file().sync_all().map_err(|_| WRITE)?;
        temp.persist_noclobber(path).map_err(|_| WRITE)?;
        Ok(())
    }

    pub(super) fn load(path: &Path) -> Outcome<Self> {
        if !json(path)
            || !path
                .symlink_metadata()
                .is_ok_and(|m| m.is_file() && m.len() <= LIMIT)
        {
            return Err(BAD);
        }
        let mut bytes = Vec::new();
        fs::File::open(path)
            .and_then(|f| f.take(LIMIT + 1).read_to_end(&mut bytes))
            .map_err(|_| BAD)?;
        if bytes.len() as u64 > LIMIT {
            return Err(BAD);
        }
        let data: Value = serde_json::from_slice(&bytes).map_err(|_| BAD)?;
        if data["schema"] == VERSION && !data["evidence"].is_object() {
            return Err(BAD);
        }
        let snapshot: Self = serde_json::from_value(data).map_err(|_| BAD)?;
        snapshot.valid().then_some(snapshot).ok_or(BAD)
    }

    pub(super) fn compare(&self, old: &Self) -> String {
        let saved = time::OffsetDateTime::from_unix_timestamp(old.saved)
            .map(|date| date.to_string())
            .unwrap_or_default();
        let mut lines = vec![format!(
            "{saved}    {}  {}    {}  {}    {}  {}\n{}    {}",
            old.name,
            old.format.label(),
            old.target,
            label("record-refs"),
            old.entries.len(),
            old.external.len(),
            old.style.id,
            old.style.locale,
        )];
        for (different, key) in [
            (
                self.format != old.format || self.target != old.target,
                "record-target",
            ),
            (self.target_sha256 != old.target_sha256, "record-bytes"),
            (self.syntax != old.syntax, "record-syntax"),
            (self.style != old.style, "record-style"),
            (self.external != old.external, "record-external"),
            (self.positions != old.positions, "record-sites"),
        ] {
            if different {
                lines.push(label(key).into());
            }
        }
        let by_key = |list: &Self| {
            list.entries
                .iter()
                .enumerate()
                .map(|(i, e)| (e.key.clone(), i))
                .collect::<HashMap<_, _>>()
        };
        let past = by_key(old);
        let now = by_key(self);
        for entry in &old.entries {
            let key = &entry.key;
            if !now.contains_key(key) {
                lines.push(format!("{}  {key}", label("record-removed")));
            }
        }
        for entry in &self.entries {
            let key = &entry.key;
            match past.get(key) {
                None => lines.push(format!("{}  {key}", label("record-added"))),
                Some(&n) if old.entries[n].csl != entry.csl => {
                    let mut fields = old.entries[n]
                        .csl
                        .as_object()
                        .into_iter()
                        .flat_map(|o| o.keys())
                        .chain(entry.csl.as_object().into_iter().flat_map(|o| o.keys()))
                        .filter(|k| old.entries[n].csl.get(k.as_str()) != entry.csl.get(k.as_str()))
                        .filter(|k| {
                            k.len() <= 64
                                && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                        })
                        .cloned()
                        .collect::<Vec<_>>();
                    fields.sort();
                    fields.dedup();
                    lines.push(format!(
                        "{}  {key}    {}",
                        label("record-edited"),
                        fields.join(", ")
                    ));
                }
                _ => {}
            }
        }
        if self
            .entries
            .iter()
            .filter(|e| past.contains_key(&e.key))
            .map(|e| &e.key)
            .ne(old
                .entries
                .iter()
                .filter(|e| now.contains_key(&e.key))
                .map(|e| &e.key))
        {
            lines.push(label("record-order").into());
        }
        let (a, b) = (&old.evidence, &self.evidence);
        if old.schema == LEGACY || self.schema == LEGACY {
            lines.push(label("record-legacy").into());
        } else {
            if let (Some(before), Some(now)) = (&old.positions, &self.positions)
                && before != now
            {
                sites(&mut lines, "-", before, now);
                sites(&mut lines, "+", now, before);
            }
            if a.sources != b.sources {
                lines.push(label("record-sources").into());
            }
            if a.external_sha256 != b.external_sha256 && old.external == self.external {
                lines.push(label("record-external").into());
            }
            if a.output_sha256 != b.output_sha256
                || a.effective != b.effective
                || a.receipt != b.receipt
            {
                lines.push(label("record-effective").into());
            }
            if let (Some(previous), Some(current)) = (&a.inputs, &b.inputs) {
                for (key, sha) in current {
                    if previous.get(key).is_some_and(|before| before != sha) {
                        lines.push(format!("{}  {key}", label("record-input-edited")));
                    }
                }
            }
            if a.conflicts != b.conflicts
                || a.metadata_warning != b.metadata_warning
                || a.missing != b.missing
            {
                lines.push(label("record-warning-change").into());
            }
            if a.blocked() || b.blocked() || a.working || b.working {
                lines.push(label("record-gaps").into());
            }
        }
        if lines.len() == 1 {
            lines.push(label("record-same").into());
        }
        if let Some(receipt) = &old.evidence.receipt {
            lines.push(label("record-earlier-settings").into());
            if let Some(style) = &old.evidence.effective {
                lines.push(format!(
                    "{}  {}  {}",
                    style.id, style.revision, style.locale
                ));
            }
            receipt.describe(&mut lines);
            lines.extend(old.options());
        }
        lines.join("\n")
    }

    pub(super) fn matches(&self, db: &Path) -> Outcome<Vec<Candidate>> {
        match_entries(db, &self.entries)
    }
}

fn json(path: &Path) -> bool {
    path.is_absolute()
        && path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("json"))
}

// Never substitute another library's work for a public ID, even if DOI,
// PMID and title all match. Only legacy entries lacking a public ID can
// offer a unique candidate from a strong identifier and a matching title.
pub(super) fn match_entries(db: &Path, entries: &[Entry]) -> Outcome<Vec<Candidate>> {
    let mut by_id = HashMap::<&str, Vec<usize>>::new();
    let mut by_title = HashMap::<&str, Vec<usize>>::new();
    let mut matched = vec![None; entries.len()];
    for (i, e) in entries.iter().enumerate() {
        if e.csl.is_null() {
            continue;
        }
        let title = e.csl["title"].as_str().ok_or(BAD)?.trim();
        let native = e.csl["id"].as_str().ok_or(BAD)?;
        if reference_domain::citation_token(&e.key).is_some() && e.key != native {
            // A published public ID and the embedded CSL identity disagree.
            continue;
        }
        if reference_domain::citation_token(native).is_some() {
            by_id.entry(native).or_default().push(i);
        } else if e.csl.get("DOI").is_some() || e.csl.get("PMID").is_some() {
            by_title.entry(title).or_default().push(i);
        }
    }
    SqliteStore::visit_identities(db, |id, key, title, doi, pmid| {
        let indices = by_id.get(key).into_iter().chain(by_title.get(title.trim()));
        for &i in indices.flatten() {
            let data = &entries[i].csl;
            if data["title"].as_str().map(str::trim) != Some(title.trim()) {
                continue;
            }
            if let Some(expected) = data["DOI"].as_str()
                && doi.map(normalized_doi) != Some(normalized_doi(expected))
            {
                continue;
            }
            if data["PMID"].as_str().is_some_and(|expected| {
                Some(normalized_pmid(expected)) != pmid.map(normalized_pmid)
            }) {
                continue;
            }
            matched[i] = Some(if matched[i].is_some() { None } else { Some(id) });
        }
    })
    .map_err(|_| "sync-library")?;
    Ok(entries
        .iter()
        .zip(matched)
        .map(|(e, id)| (e.key.clone(), id.flatten()))
        .collect())
}
