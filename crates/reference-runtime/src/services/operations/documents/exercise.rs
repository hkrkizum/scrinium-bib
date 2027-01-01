//! The desktop E2E creates only synthetic records inside its private root.
use super::{Failure, Output, Refresh, Rendering, Reviewed, Target};
use crate::services::publishing::projects;
use crate::services::word_documents::{Result as DocumentResult, label};
use reference_domain::ReferenceId;
use reference_word_docx::draft::Syntax;
use std::path::Path;

type Check = Result<(), Box<dyn std::error::Error>>;

fn rendering<'a>(style: &'a str, locale: &'a str) -> Rendering<'a> {
    Rendering {
        worker: Default::default(),
        directory: crate::services::operations::formatting::catalog_dir(),
        style,
        revision: "",
        locale,
        warning: str::to_string,
    }
}

fn inspect(
    path: &Path,
    target: Option<&Target>,
    rendering: Rendering<'_>,
) -> DocumentResult<Reviewed> {
    Refresh {
        path,
        target,
        rendering,
        baseline: None,
        verify: false,
        snapshot: None,
    }
    .inspect(|| false)?
    .ok_or(Failure::Missing)?
    .1
}

/// Exercise manuscript projects in the isolated test directory.
pub fn draft(path: &Path, dir: &Path) -> Check {
    if !dir.is_absolute()
        || crate::config::config_dir() != dir.join("config")
        || path.parent() != Some(dir)
    {
        return Err("Expected an isolated test directory".into());
    }
    let db = dir.join("library.sqlite3");
    crate::services::research::samples::seed(&db)?;
    let project = "Manuscript";
    let catalog = projects::create_manuscript_with(&db, project, path, Syntax::Standard)?;
    let target =
        Target::new(db.clone(), catalog.active().ok_or("project")?.clone()).ok_or("target")?;
    let style = "http://www.zotero.org/styles/nlm-citation-sequence";
    let read = || inspect(path, Some(&target), rendering(style, "en-US"));
    let initial = read()?;
    if !initial.allowed.is_empty()
        || !initial.after.contains("[[cite:Alpha]]")
        || !initial.after.contains("[[cite:Beta]]")
    {
        return Err("Unresolved markers must prevent output".into());
    }
    let cancel = std::sync::atomic::AtomicBool::new(false);
    if !initial.unformatted()
        || initial.book()?.page(0, &cancel)?.count == 0
        || initial
            .publish(Output::Pdf, &dir.join("unresolved.pdf"))
            .is_ok()
    {
        return Err("An unresolved draft must have a read-only proof".into());
    }
    let [alpha, beta] = crate::services::research::samples::keys(&db)?;
    let result = projects::publish(&db, project, &[ReferenceId(1), ReferenceId(2)])?;
    if result.text != format!("[[cite:{alpha}--Alpha; {beta}--Beta]]")
        || projects::publish_with(&db, project, &[ReferenceId(1)], Some("p. 45"))?.text
            != format!("[[cite:{alpha}--Alpha, p. 45]]")
    {
        return Err("Copy produced different project keys".into());
    }
    // The input files deliberately predate public IDs. Even if their keys
    // match local names, publishing a work cannot authorize an old marker.
    if !read()?.allowed.is_empty() {
        return Err("Legacy markers resolved without explicit approval".into());
    }
    let repair = |targets| -> Check {
        let plan = projects::Repairs {
            targets,
            inputs: vec![(path.to_path_buf(), projects::fingerprint(path)?)],
        };
        let review = projects::preview(&db, &target.current()?, projects::Change::Repair(plan))?;
        projects::apply(&db, &review)?;
        Ok(())
    };
    // Leave only the aliases used by the fixture in the project, so its
    // unused-key diagnostics and follow-up UI checks remain meaningful.
    repair(
        [
            (alpha, None),
            (beta, None),
            ("Alpha".into(), Some(ReferenceId(1))),
            ("Beta".into(), Some(ReferenceId(2))),
        ]
        .into(),
    )?;
    let failed = inspect(
        path,
        Some(&target),
        rendering("missing-test-style", "en-US"),
    )?;
    if !failed.unformatted()
        || !failed.allowed.is_empty()
        || failed.report.contains(label("odt-info"))
        || failed.report.contains(label("draft-info"))
        || failed.after != label("format-error")
    {
        return Err("A formatting failure must not report a successful draft".into());
    }
    let preview = read()?;
    if preview.unformatted()
        || preview.counts != (3, 2)
        || !preview.report.contains(&format!("{} 0", label("unknown")))
    {
        return Err("Unexpected preview diagnostics".into());
    }
    let body = preview.reading.as_ref().ok_or("Missing live preview")?;
    if body.sites.len() != 3
        || body.sites[0] != body.sites[2]
        || body.sites[0] == body.sites[1]
        || body.bibliography.paragraphs.len() != 2
        || !body.issues.is_empty()
        || body
            .body
            .paragraphs
            .iter()
            .any(|line| line.text.contains("[[cite:"))
        || body
            .body
            .paragraphs
            .iter()
            .filter(|p| p.spans.iter().any(|s| s.site.is_some()))
            .count()
            != 3
    {
        return Err("Inline CSL and project navigation disagree".into());
    }
    let page = preview.book()?.page(0, &cancel)?;
    if page.count == 0
        || page.rgba.len() != (page.width * page.height * 4) as usize
        || !page.rgba.iter().any(|v| *v < 160)
    {
        return Err("Empty or invalid proof".into());
    }
    let odt = catalog
        .active()
        .is_some_and(|p| p.format == projects::ProjectFormat::Odt);
    if !preview
        .report
        .contains(label(if odt { "odt-info" } else { "draft-info" }))
    {
        return Err("A formatted draft should name the export format".into());
    }
    let output_types: &[Output] = if odt {
        &[Output::Odt, Output::Pdf]
    } else {
        &[
            Output::Csl,
            Output::WordStandard,
            Output::Submission,
            Output::Pdf,
        ]
    };
    if preview.allowed != output_types {
        return Err("Incorrect export choices for manuscript format".into());
    }
    for &kind in output_types {
        let output = dir.join(kind.suffix());
        preview.publish(kind, &output)?;
        if preview.publish(kind, &output).is_ok() {
            return Err("Overwrote existing destination".into());
        }
        if matches!(kind, Output::Csl | Output::WordStandard) {
            let reopened = inspect(&output, None, rendering(style, "en-US"))?;
            if reopened.after != preview.after || reopened.counts != preview.counts {
                return Err("Reopened fields changed".into());
            }
        }
    }
    let native = if odt { Output::Odt } else { Output::Submission };
    if preview.publish(native, path).is_ok() {
        return Err("Overwrote input".into());
    }
    projects::set_syntax(
        &db,
        &target.current()?,
        Syntax::Custom {
            open: "{{".into(),
            close: "}}".into(),
        },
    )?;
    let wrong = dir.join(if odt { "syntax.odt" } else { "syntax.docx" });
    let pdf = dir.join("syntax.pdf");
    let changed = read()?;
    if preview.publish(native, &wrong).is_ok()
        || preview.publish(Output::Pdf, &pdf).is_ok()
        || wrong.exists()
        || pdf.exists()
        || !changed.allowed.is_empty()
        || changed.counts != (0, 0)
        || !changed.after.contains("{{Alpha}}")
    {
        return Err("Changed marker syntax must invalidate both preview and export".into());
    }
    projects::set_syntax(&db, &target.current()?, Syntax::Standard)?;
    if read()?.after != preview.after {
        return Err("Restored marker syntax changed the layout".into());
    }
    let removal = projects::preview(
        &db,
        &target.current()?,
        projects::Change::Remove(ReferenceId(2)),
    )?;
    projects::apply(&db, &removal)?;
    let stale = dir.join(if odt { "stale.odt" } else { "stale.docx" });
    if preview.publish(Output::Pdf, &dir.join("stale.pdf")).is_ok()
        || preview.publish(native, &stale).is_ok()
        || stale.exists()
        || !read()?.allowed.is_empty()
    {
        return Err("Stale project authorized a publication".into());
    }
    repair([("Beta".into(), Some(ReferenceId(2)))].into())?;
    if read()?.after != preview.after {
        return Err("Reinstated project work changed the layout".into());
    }
    Ok(())
}

/// Exercise the same save gates without a display or Office installation.
pub fn managed(path: &Path, dir: &Path) -> crate::services::word_documents::Result<()> {
    let style = "http://www.zotero.org/styles/nlm-citation-sequence";
    let native = inspect(path, None, rendering(style, "en-US"))?;
    let csl = dir.join(Output::Csl.suffix());
    native.publish(Output::Csl, &csl)?;
    let reread = inspect(&csl, None, rendering(style, "en-US"))?;
    if reread.allowed.contains(&Output::WordStandard)
        || reread.counts != native.counts
        || reread.after != native.after
    {
        return Err(Failure::Label("mismatch"));
    }
    reread.publish(Output::Submission, &dir.join(Output::Submission.suffix()))?;
    reread.publish(Output::BibTex, &dir.join("recovered.bib"))?;
    native.publish(
        Output::WordStandard,
        &dir.join(Output::WordStandard.suffix()),
    )?;
    Ok(())
}
