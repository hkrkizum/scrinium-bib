//! The manuscript menu, preview and independent managed projects.
#[path = "manuscripts/navigation.rs"]
mod navigation;
#[path = "manuscripts/paper.rs"]
mod paper;
#[cfg(test)]
#[path = "manuscripts/tests.rs"]
mod tests;

pub use self::navigation::{find, scroll};
#[cfg(test)]
use self::{
    navigation::{find_mark, shorten, three_pages},
    paper::{diagnostic, paper_selection},
};
use crate::{documents::manuscripts as fixtures, driver::Desktop, environment::Result};
use std::{fs, path::Path};

fn copy_contains(d: &Desktop, label: &str, x: i32, y: i32, text: &str) -> Result {
    d.copy("no selection")?;
    d.wait(label, || {
        if d.clipboard()?.contains(text) {
            return Ok(true);
        }
        d.click(x, y)?;
        d.key(&["ctrl+a", "ctrl+c"])?;
        Ok(false)
    })
}

/// Open the standalone comparison and check its actual title, even with several previews open.
pub fn show_document(d: &Desktop, library: &str, path: &Path, title: &str) -> Result {
    d.open_manuscript_preview(library)?;
    d.wait_stable("Word style selector", || {
        let sample = d.pixels(119, 148, 183, 22)?;
        let distinct = sample
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len();
        Ok((distinct > 16).then_some(sample))
    })?;
    d.click(205, 121)?;
    d.wait_stable("manuscript path focus", || {
        let sample = d.pixels(99, 107, 8, 30)?;
        let focused = sample.iter().step_by(3).any(|&v| v < 70);
        Ok(focused.then_some(sample))
    })?;
    let name = path.to_str().ok_or("Non-UTF-8 fixture path")?;
    d.copy(name)?;
    d.wait("path on clipboard", || Ok(d.clipboard()? == name))?;
    d.key(&["ctrl+a", "ctrl+v"])?;
    d.wait("manuscript path entered", || {
        Ok(d.pixels(116, 115, 145, 16)?
            .iter()
            .step_by(3)
            .any(|&v| v < 60))
    })?;
    d.key(&["Return"])?;
    copy_contains(d, "rendered Word preview", 913, 267, title)
}

/// Open and close the header action on a new library.
pub fn panel(d: &Desktop) -> Result {
    let path = d.home().join("preview.docx");
    let original = fixtures::native("Cloud atlas")?;
    fs::write(&path, &original)?;
    d.start(None, |d| {
        let library = d.window()?;
        show_document(d, &library, &path, "Cloud atlas")?;
        close(d, &library)
    })?;
    if fs::read(path)? != original {
        return Err("Comparison changed the original DOCX".into());
    }
    Ok(())
}

/// Check native and mixed documents without entering the preview.
pub fn documents(d: &Desktop) -> Result {
    fixtures::exercise_documents(&d.binary, d.home())
}

/// Prepare the managed Word project shared by the subsequent three scenarios.
pub fn drafts(d: &Desktop) -> Result {
    let root = d.home().join("add-in-free");
    fs::create_dir(&root)?;
    let path = root.join("original.docx");
    fs::write(&path, fixtures::draft("Alpha", "")?)?;
    fixtures::publish(&d.binary, &path)
}

/// Wait for the project catalog, since the application otherwise opens the standalone comparison.
pub fn open_draft_preview(d: &Desktop, library: &str) -> Result {
    d.wait("active manuscript project", || d.dark(774, 24, 58, 16, 80))?;
    d.open_manuscript_preview(library)
}

fn close(d: &Desktop, library: &str) -> Result {
    d.key(&["Escape"])?;
    d.wait("preview closed", || Ok(d.window()? == library))
}

// The managed project paths survive restarts, but its settings must not
// replace the profile used for subsequent settings tests.
fn preview(
    d: &Desktop,
    path: &Path,
    no_watch: bool,
    body: impl FnOnce(&Desktop, &str) -> Result,
) -> Result {
    let root = path.parent().ok_or("Missing manuscript directory")?;
    let config = root.join("config");
    let mut env = vec![(
        "SCRINIUM_CONFIG_DIR",
        config.to_str().ok_or("Invalid config path")?,
    )];
    if no_watch {
        env.push(("SCRINIUM_TEST_NO_WATCH", "1"))
    }
    d.start_with_env(Some(&root.join("library.sqlite3")), &env, |d| {
        let library = d.window()?;
        open_draft_preview(d, &library)?;
        body(d, &library)?;
        close(d, &library)
    })
}

fn expect_text(d: &Desktop, what: &str, text: &str) -> Result {
    copy_contains(d, what, 920, 186, text)
}

fn replace(path: &Path, data: &[u8]) -> Result {
    let temp = path.with_file_name("revision.tmp");
    fs::write(&temp, data)?;
    fs::rename(temp, path)?;
    Ok(())
}

/// Check the selection, controls and response to partial, invalid and repaired saves.
pub fn draft_panel(d: &Desktop) -> Result {
    let path = d.home().join("add-in-free/original.docx");
    let original = fs::read(&path)?;
    preview(d, &path, false, |d, _| {
        paper::links(d)?;
        paper::resize(d)?;
        d.click(90, 20)?;
        d.wait("body with inline citations", || d.varied(485, 111, 92, 21))?;
        d.click(539, 123)?;
        d.wait("inline citation details", || d.varied(1307, 113, 165, 21))?;
        d.click(226, 20)?;
        d.wait("bibliography", || d.varied(610, 82, 192, 21))?;
        d.click(154, 20)?;
        expect_text(d, "current draft", "Alpha sample")?;
        if fs::read(&path)? != original {
            return Err("Opening a comparison changed the draft".into());
        }

        fs::write(&path, b"PK")?;
        d.wait("stale preview blocked", || {
            d.error_visible(215, 43, 350, 21)
        })?;
        if !d.dark(122, 13, 3, 3, 66)? {
            return Err("Last good comparison disappeared or moved".into());
        }
        expect_text(d, "last good comparison after failed save", "Alpha sample")?;
        replace(
            &path,
            &fixtures::draft(
                "NotInProject",
                "<w:p><w:r><w:t>Invalid marker [[cite:A;</w:t></w:r></w:p>",
            )?,
        )?;
        expect_text(d, "newly missing work", "[[cite:NotInProject]]")?;
        paper::diagnostics(d)?;
        d.click(154, 20)?;
        fs::write(&path, &original)?;
        expect_text(d, "repaired reference", "Alpha sample")
    })?;
    if fs::read(&path)? != original {
        return Err("Monitoring changed the manuscript".into());
    }
    Ok(())
}

/// Verify the ODF package and rendered PDF, then exercise replacement and repair.
pub fn odt(d: &Desktop) -> Result {
    let root = d.home().join("odt-draft");
    fs::create_dir(&root)?;
    let path = root.join("original.odt");
    let original = fixtures::odt("Alpha", "", None)?;
    fs::write(&path, &original)?;
    fixtures::publish(&d.binary, &path)?;
    preview(d, &path, false, |d, _| {
        d.wait("paper with ODT text", || {
            let mut seen = [false; 256];
            for v in d.pixels(185, 180, 405, 122)? {
                seen[v as usize] = true;
            }
            Ok(seen.iter().filter(|b| **b).count() > 30)
        })?;
        d.wait("ODT citation tab", || {
            if d.dark(122, 13, 3, 3, 65)? {
                return Ok(true);
            }
            d.click(154, 20)?;
            Ok(false)
        })?;
        expect_text(d, "ODT bibliography", "Alpha sample")?;
        replace(&path, &fixtures::odt("MissingKey", "", None)?)?;
        expect_text(d, "ODT unknown key", "[[cite:MissingKey]]")?;
        fs::write(&path, &original)?;
        expect_text(d, "ODT restored", "Beta sample")
    })?;
    if fs::read(path)? != original {
        return Err("Preview changed ODT input".into());
    }
    Ok(())
}
