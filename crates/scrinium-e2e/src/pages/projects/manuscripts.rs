//! Register a manuscript, change citation notation and compare the original bytes.
use super::{ensure, first, isolated::Project, path_text, replace, restored};
use crate::{
    documents::manuscripts::{draft, odt},
    driver::Desktop,
    environment::Result,
    pages::Work,
};
use serde_json::{Value, json};
use std::{fs, path::Path};

fn active(d: &Desktop, label: &str, x: i32, y: i32) -> Result {
    d.wait(label, || Ok(d.pixels(x, y, 8, 2)?.iter().all(|v| *v < 175)))
}

fn enroll(d: &Desktop, case: &Project, path: &Path) -> Result {
    d.key(&["ctrl+shift+n"])?;
    active(d, "new project dialog", 777, 334)?;
    d.click(1042, 344)?;
    active(d, "manuscript mode", 1013, 334)?;
    d.type_text("Draft")?;
    d.key(&["ctrl+a", "ctrl+c"])?;
    d.copied("project name", "Draft")?;
    d.key(&["Tab"])?;
    d.wait("manuscript path focus", || {
        Ok(d.pixels(550, 430, 50, 9)?
            .as_chunks::<3>()
            .0
            .iter()
            .any(|p| p[0] < 128))
    })?;
    replace(d, path_text(path)?, false)?;
    d.ink("path recognized", 1030, 405, 58, 20)?;
    d.key(&["Return"])?;
    d.wait("project activation", || {
        Ok(case.catalog()?["active"] == "Draft")
    })?;
    d.wait("manuscript dialog closed", || {
        Ok(!d.dark(1013, 334, 8, 2, 176)?)
    })?;
    let catalog = case.catalog()?;
    let saved = &catalog["projects"][0];
    ensure(
        saved["syntax"] == "standard" && saved["path"] == path_text(path)?,
        "Manuscript path or default marker changed",
    )
}

fn edit(d: &Desktop) -> Result {
    d.click(775, 31)?;
    d.ink("notation menu item", 698, 149, 72, 14)?;
    d.click(750, 155)?;
    active(d, "standard notation selected", 613, 448)
}

fn copy_enabled(sample: &[u8]) -> bool {
    let (pixels, remainder) = sample.as_chunks::<3>();
    pixels.len() == 16
        && remainder.is_empty()
        && [[0, 70, 139], [0, 60, 120]]
            .iter()
            .any(|color| pixels.iter().all(|p| p == color))
}

fn copy_citation(d: &Desktop, case: &Project, label: &str, expected: &str) -> Result {
    // Plain Ctrl+C can succeed before the project catalog has loaded. Check
    // the enabled fill above the label on the Draft toolbar button first.
    d.wait_stable("enabled manuscript copy button", || {
        let sample = d.pixels(925, 22, 8, 2)?;
        Ok(copy_enabled(&sample).then_some(sample))
    })?;
    d.key(&["ctrl+shift+c"])?;
    d.copied(label, expected).map_err(|error| {
        let count = case
            .catalog()
            .map(|catalog| catalog["projects"][0]["keys"].as_array().map(Vec::len));
        format!("{error}, registered key count: {count:?}").into()
    })
}

fn pandoc(d: &Desktop, toolbar: &[u8], standard: &str) -> Result {
    let select = || -> Result {
        d.click(782, 457)?;
        active(d, "Pandoc selected", 745, 448)
    };
    select()?;
    d.key(&["Escape"])?;
    restored(d, toolbar)?;
    d.copy("pending")?;
    d.key(&["ctrl+shift+c"])?;
    d.copied("unchanged notation after cancellation", standard)?;
    edit(d)?;
    select()?;
    d.click(967, 541)
}

fn custom(d: &Desktop, case: &Project, original: &Value) -> Result {
    d.click(875, 457)?;
    active(d, "custom delimiter inputs", 862, 428)?;
    replace(d, "abc", true)?;
    d.wait("invalid delimiter warning", || {
        d.error_visible(515, 496, 350, 30)
    })?;
    d.copy("pending")?;
    d.key(&["ctrl+a", "ctrl+c"])?;
    d.copied("invalid delimiter retained", "abc")?;
    ensure(
        &case.catalog()?["projects"][0] == original,
        "Invalid notation changed project",
    )?;
    replace(d, "{{ref:", true)
}

fn approval(rgb: &[u8]) -> Option<i32> {
    // Find the solid button below the scrollable impact list.
    let rows: Vec<_> = rgb
        .as_chunks::<24>()
        .0
        .iter()
        .enumerate()
        .filter_map(|(i, row)| row.iter().step_by(3).all(|r| *r < 35).then_some(i))
        .collect();
    if rows.len() < 6 {
        return None;
    }
    Some(592 + i32::try_from((rows.first()? + rows.last()?) / 2).ok()?)
}

fn change(
    d: &Desktop,
    case: &Project,
    kind: &str,
    key: &str,
    unchanged: impl FnOnce() -> Result,
) -> Result<String> {
    let labeled = format!("{key}--Alpha");
    let standard = format!("[[cite:{labeled}]]");
    copy_citation(d, case, "manuscript citation copy", &standard)?;
    unchanged()?;
    let catalog = case.catalog()?;
    let original = &catalog["projects"][0];
    ensure(
        original["format"] == kind && original["keys"] == json!([key]),
        "Copy skipped manuscript project registration",
    )?;
    let toolbar = d.toolbar_background()?;
    edit(d)?;
    let (syntax, citation) = if kind == "word" {
        pandoc(d, &toolbar, &standard)?;
        (json!("pandoc"), format!("[@{{{labeled}}}]"))
    } else {
        custom(d, case, original)?;
        (
            json!({"custom":{"open":"{{ref:","close":"}}"}}),
            format!("{{{{ref:{labeled}}}}}"),
        )
    };
    d.wait("approve notation impact", || {
        ensure(
            &case.catalog()?["projects"][0] == original,
            "Notation applied without reviewing changed sites",
        )?;
        let Some(y) = approval(&d.pixels(950, 592, 8, 84)?) else {
            return Ok(false);
        };
        d.click(959, y)?;
        Ok(true)
    })?;
    d.wait("project notation saved", || {
        Ok(case.catalog()?["projects"][0]["syntax"] == syntax)
    })?;
    restored(d, &toolbar)?;
    Ok(citation)
}

fn manuscript(d: &Desktop, kind: &str, name: &str, bytes: &[u8]) -> Result {
    let case = Project::new(d, &format!("{kind}-copy"))?;
    let path = case.folder.join(name);
    fs::write(&path, bytes)?;
    let unchanged = || -> Result {
        ensure(
            fs::read(&path)? == bytes,
            "Project operation modified the manuscript",
        )
    };
    let key = case.create(d, Work("alpha", "Alpha"))?;
    case.reopen(d, |d| {
        first(d, &key)?;
        enroll(d, &case, &path)?;
        unchanged()
    })?;
    let mut citation = String::new();
    case.reopen(d, |d| {
        first(d, &key)?;
        citation = change(d, &case, kind, &key, unchanged)?;
        unchanged()
    })?;
    case.reopen(d, |d| {
        first(d, &key)?;
        copy_citation(d, &case, "edited citation after restart", &citation)?;
        ensure(
            case.catalog()?["projects"][0]["keys"] == json!([key]),
            "Changing notation modified project keys",
        )?;
        unchanged()
    })
}

/// Cancel a Pandoc conversion before explicitly approving it for a DOCX project.
pub fn project_docx(d: &Desktop) -> Result {
    manuscript(d, "word", "paper.docx", &draft("Alpha", "")?)
}

/// Reject an invalid custom marker before approving a valid one for an ODT project.
pub fn project_odt(d: &Desktop) -> Result {
    manuscript(d, "odt", "paper.odt", &odt("Alpha", "", None)?)
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_copy_requires_the_enabled_button_not_just_a_selected_row() {
        for color in [[0, 70, 139], [0, 60, 120]] {
            assert!(copy_enabled(&color.repeat(16)));
        }
        for color in [[255, 255, 255], [217, 227, 238], [24, 39, 52]] {
            assert!(!copy_enabled(&color.repeat(16)));
        }
        let mut partial = [0, 70, 139].repeat(16);
        partial[0] = 255;
        assert!(!copy_enabled(&partial));
        assert!(!copy_enabled(&[]));
    }

    #[test]
    fn require_six_full_rows_for_impact_approval() {
        let mut rgb = vec![255; 84 * 24];
        rgb[24 * 5..24 * 10].fill(0);
        assert_eq!(approval(&rgb), None);
        rgb[24 * 10..24 * 11].fill(0);
        assert_eq!(approval(&rgb), Some(599));
        rgb[24 * 10 + 3] = 35;
        assert_eq!(approval(&rgb), None);
    }
}
