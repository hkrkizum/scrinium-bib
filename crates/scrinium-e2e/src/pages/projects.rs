//! Bibliography publication, project cross-checks and manuscript registration.
use crate::{driver::Desktop, environment::Result};
use serde_json::Value;
use std::{fs, path::Path};

mod isolated;
mod manuscripts;
pub use self::manuscripts::{project_docx, project_odt};
mod repair;
pub use self::repair::repair;
mod scan;

fn ensure(valid: bool, error: &'static str) -> Result {
    if valid { Ok(()) } else { Err(error.into()) }
}

fn replace(d: &Desktop, text: &str, submit: bool) -> Result {
    d.copy(text)?;
    if submit {
        d.key(&["ctrl+a", "ctrl+v", "Return"])
    } else {
        d.key(&["ctrl+a", "ctrl+v"])
    }
}

fn path_text(path: &Path) -> Result<&str> {
    path.to_str()
        .ok_or_else(|| "project path is not UTF-8".into())
}

fn first(d: &Desktop, key: &str) -> Result {
    d.copy("pending")?;
    d.wait("plain key from the first row", || {
        d.key(&["ctrl+f", "Down", "Home", "ctrl+c"])?;
        Ok(d.clipboard()? == key)
    })
}

fn restored(d: &Desktop, toolbar: &[u8]) -> Result {
    d.wait(
        "dialog dismissed",
        || Ok(d.toolbar_background()? == toolbar),
    )
}

fn register(d: &Desktop, name: &str, target: &Path) -> Result {
    let toolbar = d.toolbar_background()?;
    d.key(&["ctrl+shift+n"])?;
    d.wait("project name and file inputs", || {
        d.dark(514, 407, 222, 17, 90)
    })?;
    d.type_text(name)?;
    d.key(&["Tab"])?;
    replace(d, path_text(target)?, true)?;
    d.wait("project bibliography created", || Ok(target.is_file()))?;
    restored(d, &toolbar)
}

fn references(path: &Path, keys: &[&str]) -> Result {
    let rows: Vec<Value> = serde_json::from_slice(&fs::read(path)?)?;
    let ids = rows.iter().map(|row| row["id"].as_str());
    ensure(
        ids.eq(keys.iter().copied().map(Some)),
        "Wrong order or identity in project bibliography",
    )
}

fn publish(d: &Desktop, path: &Path, ridge: &str, forest: &str) -> Result {
    first(d, ridge)?;
    register(d, "Review", path)?;
    first(d, ridge)?;
    references(path, &[])?;
    let row = || d.dark(16, 477, 32, 15, 100);
    d.wait("writing project in sidebar", row)?;
    d.click(64, 452)?;
    d.wait("writing project folded", || Ok(!row()?))?;
    d.click(64, 452)?;
    d.wait("writing project expanded", row)?;
    // Publish the clicked work even when the first row is selected.
    d.right_click(540, 297)?;
    d.ink("row menu", 551, 402, 68, 10)?;
    d.click(610, 434)?;
    d.copied("second citation", &format!("[@{forest}]"))?;
    references(path, &[forest])
}

fn repeat(d: &Desktop, path: &Path, ridge: &str, forest: &str) -> Result {
    first(d, ridge)?;
    d.key(&["shift+Down"])?;
    // Clipboard uses selection order. The file keeps first publication order.
    for toolbar in [false, false, true] {
        d.copy("pending")?;
        if toolbar {
            d.click(925, 31)?;
        } else {
            d.key(&["ctrl+shift+c"])?;
        }
        d.copied(
            "group citation after restart",
            &format!("[@{ridge}; @{forest}]"),
        )?;
        references(path, &[forest, ridge])?;
    }
    Ok(())
}

fn conflict(d: &Desktop, path: &Path, ridge: &str) -> Result {
    d.key(&["ctrl+f", "Down", "Home"])?;
    let notice = || d.dark(114, 870, 116, 16, 150);
    d.wait("clear previous status", || Ok(!notice()?))?;
    let manual = br#"[{"id":"manual"}]"#;
    fs::write(path, manual)?;
    d.copy("untouched")?;
    d.key(&["ctrl+shift+c"])?;
    d.wait("external edit warning", notice)?;
    ensure(
        d.clipboard()? == "untouched" && fs::read(path)? == manual,
        "Conflict changed the file or clipboard",
    )?;
    d.click(775, 31)?;
    d.ink("project menu", 718, 58, 94, 12)?;
    d.click(775, 66)?;
    // The menu disappears before the background selection completes. While
    // the caption is disabled, Ctrl+C can race a project switch.
    d.wait_stable("clipboard-only target enabled", || {
        let caption = d.pixels(720, 24, 76, 15)?;
        Ok(caption.iter().any(|b| *b < 100).then_some(caption))
    })?;
    first(d, ridge)?;
    d.key(&["ctrl+shift+c"])?;
    d.copied("copy without project", &format!("[@{ridge}]"))?;
    ensure(
        fs::read(path)? == manual,
        "Copy with no project changed a bibliography",
    )
}

fn existing(d: &Desktop, ridge: &str) -> Result {
    let path = d.home().join("legacy.bib");
    let original = "% preserved\n@book{prior, title={Preserved}, custom={Keep me}}\n";
    fs::write(&path, original)?;
    d.start(Some(&d.db), |d| {
        first(d, ridge)?;
        d.key(&["ctrl+shift+o"])?;
        d.ink("existing bibliography dialog", 514, 407, 222, 17)?;
        d.type_text("Legacy")?;
        d.key(&["Tab"])?;
        replace(d, path_text(&path)?, true)?;
        d.wait("existing bibliography preview", || {
            Ok(d.pixels(885, 624, 4, 5)?.iter().all(|v| *v < 170))
        })?;
        ensure(
            fs::read_to_string(&path)? == original,
            "Preview wrote the bibliography",
        )?;
        d.click(926, 617)?;
        d.wait("approval closes dialog", || {
            Ok(!d.dark(514, 391, 222, 35, 176)?)
        })?;
        ensure(
            fs::read_to_string(&path)? == original,
            "Registration wrote the bibliography",
        )?;
        d.key(&["ctrl+f", "Down", "ctrl+shift+c"])?;
        d.copied("appended citation", &format!("[@{ridge}]"))?;
        let content = fs::read_to_string(&path)?;
        ensure(
            content.starts_with(original) && content.matches(&format!("{{{ridge},")).count() == 1,
            "Unexpected bibliography after appending",
        )
    })
}

/// Verify shared-library project publication, cross-checking and append-only approval.
pub fn projects(d: &Desktop, ridge: &str, forest: &str) -> Result {
    let folder = d.home().join("review");
    fs::create_dir(&folder)?;
    let target = folder.join("references.json");
    let article = folder.join("main.qmd");
    let draft = b"---\nbibliography: references.json\n---\n\nDraft\n";
    fs::write(&article, draft)?;
    d.start(Some(&d.db), |d| publish(d, &target, ridge, forest))?;
    d.start(Some(&d.db), |d| {
        repeat(d, &target, ridge, forest)?;
        scan::compare(d, &target, ridge, forest)?;
        conflict(d, &target, ridge)
    })?;
    ensure(
        fs::read(article)? == draft,
        "Copy changed the Quarto manuscript",
    )?;
    existing(d, ridge)
}
