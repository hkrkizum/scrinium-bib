//! User workflows. Screen details belong in pages.
use crate::{
    driver::Desktop,
    environment::Result,
    pages::{self, Work},
};
use std::time::Duration;

/// Matched subset of library.references, never credited as a full-suite pass.
pub fn pilot(d: &Desktop, case: &str) -> Result {
    d.scenario("library.pilot");
    references(d, Some(case))?;
    println!("PASS library.pilot");
    Ok(())
}

fn references(d: &Desktop, case: Option<&str>) -> Result<(String, String)> {
    use crate::pages::library;
    let full = case.is_none();
    let case = case.unwrap_or_default();
    let a = Work("alpine", "ridge");
    let b = Work("boreal", "forest");
    let (ridge, forest) = d.start(None, |d| {
        pages::ready(d)?;
        if case == "pilot-exit" {
            d.interrupt()?;
            d.wait("unexpected exit", || Ok(false))?;
        }
        if case == "pilot-timeout" {
            d.wait_for("forced deadline", Duration::from_millis(200), || Ok(false))?;
        }
        if full {
            library::shortcuts(d)?;
        }
        let ridge = a.register(d)?;
        if full {
            library::cancel_trash(d)?;
        }
        pages::new_work(d)?;
        let forest = b.register(d)?;
        if ridge == forest {
            return Err("duplicate citation identity".into());
        }
        Ok((ridge, forest))
    })?;
    d.start(Some(&d.db), |d| {
        a.persisted(d, &ridge)?;
        b.persisted(d, &forest)?;
        if full {
            library::sort(d, &ridge, &forest)?;
        }
        if case == "pilot-wrong" {
            a.search(d, &forest, Duration::from_secs(1))?;
        }
        a.search(d, &ridge, Duration::from_secs(25))?;
        b.search(d, &forest, Duration::from_secs(25))?;
        if full {
            library::save(d)?;
        }
        Ok(())
    })?;
    if full {
        d.start(Some(&d.db), |d| library::reopen(d, &ridge, &forest))?;
    }
    Ok((ridge, forest))
}

fn scenario<T>(d: &Desktop, id: &str, run: impl FnOnce(&Desktop) -> Result<T>) -> Result<T> {
    d.scenario(id);
    println!("START {id}");
    match run(d) {
        Ok(value) => {
            println!("PASS {id}");
            Ok(value)
        }
        Err(e) => Err(format!("{id}: {e}").into()),
    }
}

fn retired(d: &Desktop) -> Result {
    for flag in [
        "--word-pick",
        "--word-picker-preview",
        "--writer",
        "--writer-sample",
    ] {
        let mut child = crate::environment::Owned::spawn(
            d.command(&d.binary).arg(flag).env("GPUI_HEADLESS", "1"),
        )?;
        let status = child.wait(Duration::from_secs(10))?;
        if status.code() != Some(2) {
            return Err(format!("{flag} expected 2, observed {status}").into());
        }
    }
    Ok(())
}

/// Execute related operations in one profile. The launcher reconciles IDs.
pub fn suite(d: &Desktop, suite: &str) -> Result {
    match suite {
        "library" => {
            scenario(d, "library.retired-commands", retired)?;
            let (ridge, forest) = scenario(d, "library.references", |d| references(d, None))?;
            scenario(d, "library.workspace", pages::workspace::exercise)?;
            scenario(d, "library.research", pages::research::research)?;
            scenario(d, "library.discovery", pages::research::discovery)?;
            scenario(d, "library.analysis", pages::research::analysis)?;
            scenario(d, "library.review", pages::research::review)?;
            scenario(d, "library.appraisal", pages::research::appraisal)?;
            scenario(d, "library.extraction", pages::research::extraction)?;
            scenario(d, "library.projects", |d| {
                pages::projects::projects(d, &ridge, &forest)
            })?;
            scenario(d, "library.output", pages::output::output)?;
            scenario(d, "library.sidebar", pages::sidebar::sidebar)?;
            scenario(d, "library.writing", |d| pages::writing::writing(d, &ridge))?;
            scenario(d, "library.recovery", pages::recovery::recovery)?;
            scenario(d, "library.updates", pages::recovery::updates)?;
        }
        "manuscripts" => {
            scenario(d, "manuscripts.panel", pages::manuscripts::panel)?;

            use crate::pages::settings;
            scenario(d, "manuscripts.commands", settings::commands)?;
            scenario(d, "manuscripts.repair", pages::projects::repair)?;
            scenario(d, "manuscripts.project-docx", pages::projects::project_docx)?;
            scenario(d, "manuscripts.project-odt", pages::projects::project_odt)?;
            scenario(d, "manuscripts.documents", pages::manuscripts::documents)?;
            scenario(d, "manuscripts.drafts", pages::manuscripts::drafts)?;
            scenario(
                d,
                "manuscripts.draft-panel",
                pages::manuscripts::draft_panel,
            )?;
            scenario(d, "manuscripts.find", pages::manuscripts::find)?;
            scenario(d, "manuscripts.scroll", pages::manuscripts::scroll)?;
            scenario(d, "manuscripts.odt", pages::manuscripts::odt)?;
            scenario(d, "manuscripts.licenses", settings::licenses)?;
            scenario(d, "manuscripts.theme", settings::theme)?;
            scenario(d, "manuscripts.font", settings::font)?;
            scenario(d, "manuscripts.language", settings::language)?;
        }
        _ => return Err(format!("unknown suite {suite}").into()),
    }
    Ok(())
}
