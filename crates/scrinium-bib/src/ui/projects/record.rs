//! Explicit, local project records for transfer and revision comparison.
mod evidence;
use self::evidence::Evidence;
mod portable;
mod receipts;
#[cfg(test)]
mod tests;
mod view;

#[cfg(test)]
use self::portable::match_entries;
use self::portable::{Entry, Position, Snapshot, Style, VERSION};
use super::{LibraryView, Path, PathBuf, ReferenceId, label, store};
use reference_citation::{catalog::Catalog, quarto};
use reference_storage::SqliteStore;
use reference_word_docx::draft::{Draft, Syntax};
use serde::{Deserialize, Serialize};

type Outcome<T> = Result<T, &'static str>;
type Candidate = (String, Option<ReferenceId>);
const BAD: &str = "record-error";
const WRITE: &str = "record-write";
const INCOMPLETE: &str = "record-incomplete";
const CHANGED: &str = "project-changed";

fn basename(path: &Path) -> Outcome<String> {
    path.file_name()
        .and_then(|s| s.to_str())
        .map(str::to_owned)
        .ok_or(BAD)
}

fn source_name(files: &[PathBuf], file: &Path) -> Outcome<String> {
    let name = basename(file)?;
    if files
        .iter()
        .filter(|p| p.file_name() == file.file_name())
        .count()
        > 1
    {
        let index = files.iter().position(|p| p == file).ok_or(INCOMPLETE)?;
        return Ok(format!("{}-{name}", index + 1));
    }
    Ok(name)
}

fn positions(p: &store::Project, files: &[PathBuf]) -> Outcome<Option<Vec<Position>>> {
    let mut rows = Vec::new();
    if p.is_manuscript() {
        let name = basename(&p.path)?;
        let (draft, paragraphs) =
            Draft::preview_with(&p.path, &p.syntax).map_err(|_| INCOMPLETE)?;
        for (line, para) in paragraphs.iter().enumerate() {
            if !para.issues.is_empty() {
                return Err(INCOMPLETE);
            }
            for (_, n) in &para.sites {
                let site = draft.sites().get(*n).ok_or(INCOMPLETE)?;
                for (i, key) in site.keys.iter().enumerate() {
                    rows.push(Position {
                        source: name.clone(),
                        line: line + 1,
                        ordinal: Some(n + 1),
                        key: key.clone(),
                        page: draft
                            .group_pages(*n)
                            .and_then(|pages| pages.get(i))
                            .cloned()
                            .or_else(|| site.page.clone()),
                    });
                }
            }
        }
    } else if files.is_empty() {
        return Ok(None);
    } else {
        use reference_citation::quarto::scan;
        let report = scan::check_project(files, &p.all_keys(), &p.path);
        if !report.complete() || report.bibliography != scan::BibliographyStatus::Confirmed {
            return Err(INCOMPLETE);
        }
        for hit in report.occurrences {
            rows.push(Position {
                source: source_name(files, &hit.file)?,
                line: hit.line,
                ordinal: hit.position,
                key: hit.key,
                page: hit.locator,
            });
        }
    }
    Ok(Some(rows))
}

fn capture(
    db: &Path,
    p: &store::Project,
    style: Style,
    files: &[PathBuf],
    allow_missing: bool,
) -> Outcome<Snapshot> {
    let snapshot = collect(db, p, style, files, allow_missing)?;
    if !store::load(db)?.projects.contains(p) {
        return Err(CHANGED);
    }
    Ok(snapshot)
}

fn collect(
    db: &Path,
    p: &store::Project,
    mut style: Style,
    files: &[PathBuf],
    allow_missing: bool,
) -> Outcome<Snapshot> {
    p.verify_output()?;
    p.verify_filter()?;
    p.verify_identity(db)?;
    let before = store::fingerprint(&p.path)?;
    if files.iter().any(|path| {
        !path
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && m.len() <= 16 * 1024 * 1024)
    }) {
        return Err(INCOMPLETE);
    }
    let stamps = files
        .iter()
        .map(|path| store::fingerprint(path))
        .collect::<Outcome<Vec<_>>>()?;
    let mut evidence = Evidence {
        sources: files
            .iter()
            .zip(&stamps)
            .map(|(path, sha)| Ok((source_name(files, path)?, sha.clone())))
            .collect::<Outcome<_>>()?,
        external_sha256: p.seed.as_ref().map(|seed| seed.fingerprint().to_owned()),
        ..Evidence::default()
    };
    if p.is_manuscript() {
        evidence.metadata_warning = crate::services::word_documents::inspect_privacy(&p.path)
            .map_or(true, |result| result.is_some());
    }
    let positions = match positions(p, files) {
        Err(INCOMPLETE) if allow_missing => {
            evidence.incomplete = true;
            None
        }
        other => other?,
    };
    let keys = p.all_keys();
    let registered = keys.iter().collect::<std::collections::HashSet<_>>();
    let mut cited = std::collections::HashSet::new();
    for row in positions.iter().flatten() {
        if cited.insert(row.key.as_str()) && !registered.contains(&row.key) {
            evidence.missing.push(row.key.clone());
        }
    }
    if !allow_missing && !evidence.missing.is_empty() {
        return Err("record-unresolved");
    }
    let mut works = SqliteStore::read_available(db, &p.ids).map_err(|_| "sync-library")?;
    if p.is_manuscript() {
        crate::ui::styles::journals::apply_at(&crate::ui::styles::journals::path(), &mut works)
            .map_err(|_| BAD)?;
    }
    let works = works
        .into_iter()
        .map(|r| (r.id, r))
        .collect::<std::collections::HashMap<_, _>>();
    let mut inputs = std::collections::BTreeMap::new();
    let mut entries = Vec::new();
    for (id, key) in p.ids.iter().zip(&p.keys) {
        match works.get(id) {
            Some(work) if work.citation_key.publication() == p.source_key(key) => {
                // The Word/Writer resolver considers every URL, while CSL can
                // describe only one. Fingerprint the exact public work the
                // renderer uses after applying the journal dictionary.
                if p.is_manuscript() && cited.contains(key.as_str()) {
                    let identity = p.word_identity.as_deref().ok_or(BAD)?;
                    match reference_word::protocol::Work::new(identity, work) {
                        Ok(resolved) => {
                            // Changing alias groups can change bibliography
                            // cardinality even with identical public fields.
                            let identity = serde_json::to_vec(&(
                                p.source_key(key),
                                resolved.record().fingerprint,
                            ))
                            .map_err(|_| BAD)?;
                            inputs.insert(key.clone(), evidence::hash(&identity));
                        }
                        Err(_) if allow_missing => evidence.missing.push(key.clone()),
                        Err(_) => return Err("record-unresolved"),
                    }
                }
                if reference_word::protocol::doi_conflict(&work.bibliography) {
                    evidence.conflicts.push(key.clone());
                }
                entries.push(Entry::new(key, work)?);
            }
            _ if allow_missing => {
                evidence.missing.push(key.clone());
                entries.push(Entry {
                    key: key.clone(),
                    csl: serde_json::Value::Null,
                });
            }
            _ => return Err(BAD),
        }
    }
    if p.is_manuscript() {
        evidence.inputs = Some(inputs);
    }
    if !p.matches_publication(
        &p.ids
            .iter()
            .filter_map(|id| works.get(id).cloned())
            .collect::<Vec<_>>(),
    )? {
        if !allow_missing {
            return Err("record-drift");
        }
        evidence.drift = true;
    }
    if !style.id.is_empty()
        && let Ok(resolved) =
            Catalog::open(crate::ui::styles::catalog_dir()).and_then(|c| c.resolve(&style.id))
    {
        style.revision = resolved.revision;
    }
    if store::fingerprint(&p.path)? != before
        || files
            .iter()
            .zip(stamps)
            .any(|(path, digest)| store::fingerprint(path) != Ok(digest))
    {
        return Err(CHANGED);
    }
    Ok(Snapshot {
        evidence,
        schema: VERSION.into(),
        saved: time::OffsetDateTime::now_utc().unix_timestamp(),
        name: p.name.clone(),
        target: basename(&p.path)?,
        target_sha256: before,
        format: p.format,
        syntax: p.syntax.clone(),
        style,
        entries,
        external: p
            .seed
            .as_ref()
            .map(|seed| seed.keys.clone())
            .unwrap_or_default(),
        positions,
    })
}

struct Comparison {
    path: PathBuf,
    seal: String,
    candidates: Vec<Candidate>,
    report: String,
}

fn compare(db: &Path, p: &store::Project, current: &Snapshot, path: &Path) -> Outcome<Comparison> {
    if !path
        .symlink_metadata()
        .is_ok_and(|m| m.is_file() && m.len() <= 8 * 1024 * 1024)
    {
        return Err(BAD);
    }
    let path = path.canonicalize().map_err(|_| BAD)?;
    let seal = store::fingerprint(&path)?;
    let prior = Snapshot::load(&path)?;
    if store::fingerprint(&path)? != seal {
        return Err(CHANGED);
    }

    if prior.evidence.blocked() || prior.evidence.working {
        return Ok(Comparison {
            path,
            seal,
            candidates: Vec::new(),
            report: format!("{}\n{}", current.compare(&prior), label("record-gaps")),
        });
    }
    let mut candidates = prior.matches(db)?;
    candidates.retain(|(key, _)| !p.seed.as_ref().is_some_and(|seed| seed.keys.contains(key)));
    let found = candidates.iter().filter(|(_, id)| id.is_some()).count();
    let report = format!(
        "{}  {}   {}  {}\n{}\n{}",
        label("record-match"),
        found,
        label("record-review"),
        candidates.len() - found,
        current.compare(&prior),
        label("record-ready")
    );
    Ok(Comparison {
        path,
        seal,
        candidates,
        report,
    })
}

/// Bind the rendered copy to the source and current records before export.
/// The preview separately rechecks its own source and resolution at save time.
pub(crate) fn rendered(
    db: &Path,
    p: &store::Project,
    revision: &reference_word_docx::review::Revision,
) -> Outcome<impl FnOnce(&Path) -> Outcome<()> + use<>> {
    let snapshot = capture(db, p, Style::default(), &[], false)?;
    let revision = revision.clone();
    Ok(move |path: &Path| receipts::remember(&evidence::receipts(), &snapshot, path, &revision))
}
