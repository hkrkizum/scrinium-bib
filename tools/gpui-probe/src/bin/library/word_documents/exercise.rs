//! The desktop E2E creates only synthetic records inside its private root.
use super::{Output, drafts::Target, inspect, label};
use crate::styles::projects;
use reference_domain::ReferenceId;
use std::path::Path;

type Check = Result<(), Box<dyn std::error::Error>>;

pub(crate) fn draft(path: &Path, dir: &Path) -> Check {
    if !dir.is_absolute()
        || crate::config::config_dir() != dir.join("config")
        || path.parent() != Some(dir)
    {
        return Err("Expected an isolated test directory".into());
    }
    let db = dir.join("library.sqlite3");
    crate::writer::sample(&db)?;
    let project = "Word draft";
    let catalog = projects::create_word(&db, project, path)?;
    let target =
        Target::new(db.clone(), catalog.active().ok_or("project")?.clone()).ok_or("target")?;
    let style = "http://www.zotero.org/styles/nlm-citation-sequence";
    let read = || target.inspect(target.current()?, style, "en-US");
    let initial = read()?;
    if !initial.allowed.is_empty()
        || !initial.after.contains("@Alpha")
        || !initial.after.contains("@Beta")
    {
        return Err("Unresolved markers must prevent output".into());
    }
    let result = projects::publish(&db, project, &[ReferenceId(1), ReferenceId(2)])?;
    if result.text != "[@Alpha; @Beta]" {
        return Err("Copy produced different project keys".into());
    }
    let preview = read()?;
    if preview.counts != (3, 2) || !preview.report.contains(&format!("{} 0", label("unknown"))) {
        return Err("Unexpected preview diagnostics".into());
    }
    for kind in [Output::Csl, Output::WordStandard, Output::Submission] {
        let output = dir.join(kind.suffix());
        preview.save(kind, &output)?;
        if preview.save(kind, &output).is_ok() {
            return Err("Overwrote existing destination".into());
        }
        if kind != Output::Submission {
            let reopened = inspect(&output, style, "en-US")?;
            if reopened.after != preview.after || reopened.counts != preview.counts {
                return Err("Reopened fields changed".into());
            }
        }
    }
    if preview.save(Output::Submission, path).is_ok() {
        return Err("Overwrote input".into());
    }
    let removal = projects::preview(
        &db,
        &target.current()?,
        projects::Change::Remove(ReferenceId(2)),
    )?;
    projects::apply(&db, &removal)?;
    let stale = dir.join("stale.docx");
    if preview.save(Output::Csl, &stale).is_ok() || stale.exists() || !read()?.allowed.is_empty() {
        return Err("Stale project authorized a publication".into());
    }
    projects::publish(&db, project, &[ReferenceId(2)])?;
    if read()?.after != preview.after {
        return Err("Reinstated project work changed the layout".into());
    }
    Ok(())
}
