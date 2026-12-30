//! A byte-identical output may have several independent sources or editions.
//! Keep one immutable receipt per distinct set of rendering inputs.
use super::*;
use reference_word_docx::review::Revision;
use std::{
    fs,
    io::{ErrorKind, Write},
};

const LIMIT: usize = 512;
const MISMATCH: &str = "record-output-error";

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Edition {
    style: Style,
    application: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub(super) enum Match {
    Legacy,
    Unique(String),
    Selected(String),
    Ambiguous(Vec<Edition>),
}

fn version(app: &str) -> bool {
    !app.is_empty()
        && app.len() <= 128
        && app
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
}

impl Match {
    pub(super) fn valid(&self, style: Option<&Style>) -> bool {
        match self {
            Self::Legacy => style.is_none(),
            Self::Unique(app) | Self::Selected(app) => style.is_some() && version(app),
            Self::Ambiguous(editions) => {
                style.is_none()
                    && (2..=LIMIT).contains(&editions.len())
                    && editions
                        .iter()
                        .all(|e| e.style.valid() && version(&e.application))
            }
        }
    }

    pub(super) fn describe(&self, lines: &mut Vec<String>) {
        match self {
            Self::Legacy => lines.push(label("record-receipt-old").into()),
            Self::Unique(app) => lines.push(format!("Scrinium Bib {app}")),
            Self::Selected(app) => {
                lines.push(format!("{}  Scrinium Bib {app}", label("record-manual")))
            }
            Self::Ambiguous(editions) => {
                lines.push(format!("{}  {}", label("record-ambiguous"), editions.len()));
            }
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    source: String,
    output: String,
    references: String,
    edition: Edition,
}

pub(super) fn lookup(
    root: &Path,
    output: &str,
    snapshot: &Snapshot,
) -> Outcome<(Option<Match>, Option<Style>)> {
    let folder = root.join(output);
    let old = root.join(format!("{output}.json"));
    match folder.symlink_metadata() {
        Ok(m) if m.is_dir() => {}
        Err(e) if e.kind() == ErrorKind::NotFound => {
            return Ok((legacy(&old, output, snapshot)?, None));
        }
        _ => return Err(BAD),
    }
    let references = snapshot.references_digest()?;
    let mut found = Vec::new();
    let mut checked = 0;
    let mut changed = false;
    for entry in fs::read_dir(&folder).map_err(|_| BAD)? {
        let file = entry.map_err(|_| BAD)?.path();
        if file.extension().is_none_or(|e| e != "json") {
            continue;
        }
        checked += 1;
        if checked > LIMIT {
            return Err(BAD);
        }
        let raw = crate::config::legacy_text(&file, 32 * 1024)
            .map_err(|_| BAD)?
            .ok_or(BAD)?;
        if file.file_stem().and_then(|s| s.to_str()) != Some(&evidence::hash(raw.as_bytes())) {
            return Err(BAD);
        }
        let saved: Receipt = serde_json::from_str(&raw).map_err(|_| BAD)?;
        if saved.output != output
            || !saved.edition.style.valid()
            || !version(&saved.edition.application)
        {
            return Err(BAD);
        }
        if saved.source == snapshot.target_sha256 {
            if saved.references == references {
                found.push(saved.edition);
            } else {
                changed = true;
            }
        }
    }
    match found.len() {
        0 if changed => Err(MISMATCH),
        0 => Ok((Some(legacy(&old, output, snapshot)?.ok_or(MISMATCH)?), None)),
        1 => {
            let edition = found.pop().ok_or(BAD)?;
            Ok((
                Some(Match::Unique(edition.application)),
                Some(edition.style),
            ))
        }
        _ => {
            found.sort();
            Ok((Some(Match::Ambiguous(found)), None))
        }
    }
}

// Older releases indexed a single receipt by output bytes and could overwrite
// it. Retain that provenance for review, never infer an applied style from it.
fn legacy(file: &Path, output: &str, snapshot: &Snapshot) -> Outcome<Option<Match>> {
    let Some(raw) = crate::config::legacy_text(file, 32 * 1024).map_err(|_| BAD)? else {
        return Ok(None);
    };
    let saved: serde_json::Value = serde_json::from_str(&raw).map_err(|_| BAD)?;
    if saved["source"] != snapshot.target_sha256 || saved["output"] != output {
        return Err(MISMATCH);
    }
    Ok(Some(Match::Legacy))
}

pub(super) fn remember(
    root: &Path,
    snapshot: &Snapshot,
    destination: &Path,
    revision: &Revision,
) -> Outcome<()> {
    let application = env!("CARGO_PKG_VERSION");
    let receipt = Receipt {
        source: snapshot.target_sha256.clone(),
        output: store::fingerprint(destination)?,
        references: snapshot.references_digest()?,
        edition: Edition {
            application: application.into(),
            style: Style {
                id: revision.id.clone(),
                revision: revision.revision.clone(),
                locale: revision.locale.clone(),
            },
        },
    };
    if !receipt.edition.style.valid() || !version(application) {
        return Err(BAD);
    }
    let folder = root.join(&receipt.output);
    fs::create_dir_all(&folder).map_err(|_| WRITE)?;
    if !folder.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return Err(WRITE);
    }
    let bytes = serde_json::to_vec(&receipt).map_err(|_| BAD)?;
    let id = evidence::hash(&bytes);
    let path = folder.join(format!("{id}.json"));
    let mut temp = tempfile::NamedTempFile::new_in(&folder).map_err(|_| WRITE)?;
    temp.write_all(&bytes).map_err(|_| WRITE)?;
    temp.as_file().sync_all().map_err(|_| WRITE)?;
    match temp.persist_noclobber(&path) {
        Ok(_) => Ok(()),
        Err(e)
            if e.error.kind() == ErrorKind::AlreadyExists
                && crate::config::legacy_text(&path, 32 * 1024)
                    .map_err(|_| WRITE)?
                    .is_some_and(|s| s.as_bytes() == bytes) =>
        {
            Ok(())
        }
        _ => Err(WRITE),
    }
}

impl Edition {
    fn caption(&self) -> String {
        format!(
            "{}  {}  {}  Scrinium Bib {}",
            self.style.id, self.style.revision, self.style.locale, self.application
        )
    }
}

impl Snapshot {
    pub(super) fn options(&self) -> Vec<String> {
        if let Some(Match::Ambiguous(editions)) = &self.evidence.receipt {
            return editions.iter().map(Edition::caption).collect();
        }
        Vec::new()
    }
}

// A selection belongs to one exact manuscript, output and set of citation
// inputs. Never infer provenance from the position of a result in the list.
#[derive(Clone)]
pub(super) struct Choice {
    source: String,
    output: String,
    references: String,
    edition: Edition,
}

impl Choice {
    pub(super) fn caption(&self) -> String {
        self.edition.caption()
    }

    pub(super) fn apply(&self, fresh: &mut Snapshot) -> Outcome<()> {
        if fresh.target_sha256 != self.source
            || fresh.evidence.output_sha256.as_ref() != Some(&self.output)
            || fresh.references_digest()? != self.references
            || !matches!(&fresh.evidence.receipt, Some(Match::Ambiguous(found)) if found.contains(&self.edition))
        {
            return Err("record-stale-choice");
        }
        fresh.evidence.effective = Some(self.edition.style.clone());
        fresh.evidence.receipt = Some(Match::Selected(self.edition.application.clone()));
        Ok(())
    }
}

impl Snapshot {
    pub(super) fn choices(&self) -> Outcome<Vec<Choice>> {
        let Some(Match::Ambiguous(editions)) = &self.evidence.receipt else {
            return Ok(Vec::new());
        };
        let output = self.evidence.output_sha256.as_ref().ok_or(BAD)?;
        let references = self.references_digest()?;
        Ok(editions
            .iter()
            .map(|edition| Choice {
                source: self.target_sha256.clone(),
                output: output.clone(),
                references: references.clone(),
                edition: edition.clone(),
            })
            .collect())
    }
}
