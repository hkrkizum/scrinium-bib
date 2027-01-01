//! Authoring, citation locations and non-destructive transfer to a project.
use super::output::{manager, preview};
use crate::{driver::Desktop, environment::Result};
use serde_json::{Value, json};
use std::{fs, path::Path};

fn page(d: &Desktop, expected: &str) -> Result {
    d.copy("pending")?;
    d.wait(&format!("rendered page {expected}"), || {
        if !preview(d)? || !d.dark(1510, 97, 60, 24, 80)? {
            return Ok(false);
        }
        d.click(1545, 109)?;
        d.key(&["ctrl+a", "ctrl+c"])?;
        Ok(d.clipboard()? == expected && preview(d)?)
    })
}
fn guard(d: &Desktop, main: &str, key: Option<&str>) -> Result {
    if let Some(k) = key {
        d.key(&[k])?
    } else {
        d.click(1568, 26)?
    }
    d.wait("save, discard or stay", || {
        if d.window()? == main {
            return Err("unsaved paper closed".into());
        }
        Ok(d.pixels(764, 492, 3, 6)?.iter().all(|b| *b < 180))
    })
}
fn site(d: &Desktop, y: i32) -> Result {
    let option = || d.pixels(585, y - 5, 105, 10);
    let before = option()?;
    d.click(606, 108)?;
    d.wait_stable("citation site menu", || {
        let row = option()?;
        Ok((row != before && d.dark(560, 135, 220, 15, 80)?).then_some(row))
    })?;
    d.click(642, y)
}
fn papers(db: &Path) -> Result<toml::Value> {
    let config: toml::Value = toml::from_str(&fs::read_to_string(db.with_extension("toml"))?)?;
    Ok(config
        .get("papers")
        .cloned()
        .unwrap_or_else(|| toml::Value::Table(toml::Table::new())))
}
fn validate_entry(db: &Path, key: &str, locator: &str) -> Result {
    let papers = papers(db)?;
    let entry = papers
        .get("Article")
        .and_then(|p| p.get("entries"))
        .and_then(|e| e.get(0))
        .ok_or("missing entry")?;
    for (field, expected) in [("key", key), ("page", locator)] {
        if entry.get(field).and_then(toml::Value::as_str) != Some(expected) {
            return Err(format!("expected {field}={expected}, observed {entry:?}").into());
        }
    }
    Ok(())
}
fn save(d: &Desktop, key: &str) -> Result {
    let main = d.window()?;
    d.copy("waiting")?;
    d.wait("first row", || d.dark(500, 255, 42, 17, 80))?;
    d.click(540, 265)?;
    d.key(&["ctrl+c"])?;
    d.copied("initial selection", key)?;
    d.click(1260, 31)?;
    d.wait("output toolbar", || d.dark(1248, 166, 95, 20, 80))?;
    d.click(1260, 171)?;
    manager(d, &main)?;
    d.click(1540, 108)?;
    d.type_text("144")?;
    page(d, "144")?;
    let style = d.window()?;
    d.key(&["alt+j"])?;
    d.wait("main with draft", || Ok(d.window()? == main))?;
    let initial = d.pixels(355, 192, 125, 19)?;
    d.click(528, 233)?;
    d.wait("sort behind draft", || {
        Ok(initial != d.pixels(355, 192, 125, 19)?)
    })?;
    d.click(528, 233)?;
    d.key(&["alt+j"])?;
    d.wait("return to draft", || Ok(d.window()? == style))?;
    page(d, "144")?;
    guard(d, &main, Some("Escape"))?;
    d.key(&["Escape"])?;
    page(d, "144")?;
    guard(d, &main, None)?;
    d.click(1026, 498)?;
    page(d, "144")?;
    guard(d, &main, None)?;
    d.click(808, 498)?;
    d.wait("empty name rejected", || {
        Ok(d.pixels(535, 458, 355, 38)?
            .as_chunks::<3>()
            .0
            .iter()
            .any(|p| p[0].saturating_sub(p[2]) > 75))
    })?;
    d.key(&["Escape"])?;
    page(d, "144")?;
    d.click(123, 834)?;
    d.wait("paper name", || d.dark(1085, 346, 60, 16, 80))?;
    d.click(520, 355)?;
    d.type_text("Article")?;
    d.click(1110, 354)?;
    d.wait("saved manuscript", || {
        Ok(papers(&d.db)?.get("Article").is_some())
    })?;
    validate_entry(&d.db, key, "144")?;
    d.wait_stable("paper header", || {
        if preview(d)? && d.dark(371, 68, 60, 15, 80)? {
            return Ok(Some(d.pixels(371, 68, 89, 15)?));
        }
        Ok(None)
    })?;
    page(d, "144")?;
    d.key(&["ctrl+a", "1", "4", "5"])?;
    page(d, "145")?;
    guard(d, &main, Some("alt+shift+c"))?;
    d.click(808, 497)?;
    d.wait("saved and closed", || Ok(d.window()? == main))?;
    validate_entry(&d.db, key, "145")
}
fn choose(d: &Desktop) -> Result {
    d.wait("saved paper", || d.dark(1019, 378, 83, 19, 80))?;
    d.click(1052, 387)?;
    d.wait("review paper", || d.dark(1024, 590, 62, 15, 80))?;
    d.click(1054, 597)?;
    page(d, "145")
}
pub(super) fn exports(d: &Desktop) -> Result<usize> {
    let dir = d.config.with_file_name("exports");
    if !dir.is_dir() {
        return Ok(0);
    }
    Ok(fs::read_dir(dir)?
        .collect::<std::io::Result<Vec<_>>>()?
        .iter()
        .filter(|e| e.path().extension().is_some_and(|s| s == "json"))
        .count())
}
pub(super) fn reopen(d: &Desktop, db: &Path, key: &str, track: bool) -> Result {
    let main = d.window()?;
    d.open_style_manager()?;
    manager(d, &main)?;
    d.click(123, 834)?;
    choose(d)?;
    site(d, 141)?;
    d.wait("second locator empty", || {
        Ok(preview(d)? && !d.dark(1520, 101, 60, 14, 80)?)
    })?;
    d.click(1540, 108)?;
    d.type_text("177")?;
    page(d, "177")?;
    let button = || -> Result<Option<Vec<u8>>> {
        let p = d.pixels(975, 581, 70, 20)?;
        let found = [[0, 70, 139], [0, 60, 120]].iter().any(|color| {
            p.as_chunks::<3>()
                .0
                .windows(45)
                .any(|line| line.iter().all(|v| v == color))
        });
        Ok(found.then_some(p))
    };
    let dest = db.with_file_name("references.json");
    d.click(1282, 834)?;
    d.wait_stable("CSL JSON review", button)?;
    d.copy("pending")?;
    d.click(508, 593)?;
    d.copied("Quarto citation", &format!("[@{key}]"))?;
    if track {
        d.click(658, 594)?;
    }
    d.click(993, 594)?;
    d.wait("published bibliography", || Ok(dest.is_file()))?;
    if track {
        d.wait("local registration", || Ok(exports(d)? > 0))?;
    }
    let before = fs::read(&dest)?;
    if serde_json::from_slice::<Value>(&before)?
        != json!([{"id":key,"type":"article-journal","title":"alpine"}])
    {
        return Err("incorrect bibliography or leaked locator".into());
    }
    d.wait("closed export", || Ok(preview(d)? && button()?.is_none()))?;
    d.click(1282, 834)?;
    d.wait_stable("second export", button)?;
    d.click(993, 594)?;
    d.wait("existing file warning", || d.dark(456, 569, 200, 12, 80))?;
    if fs::read(&dest)? != before {
        return Err("overwrote bibliography".into());
    }
    d.key(&["Escape"])?;
    page(d, "177")?;
    site(d, 225)?;
    page(d, "145")?;
    d.click(1540, 108)?;
    d.key(&["ctrl+a"])?;
    d.type_text("147")?;
    page(d, "147")?;
    guard(d, &main, None)?;
    d.click(940, 497)?;
    d.wait("discarded", || Ok(d.window()? == main))?;
    validate_entry(db, key, "145")
}

fn update_row(image: &[u8]) -> Option<i32> {
    let mut rows = image
        .as_chunks::<330>()
        .0
        .iter()
        .enumerate()
        .filter_map(|(i, row)| {
            (row.as_chunks::<3>()
                .0
                .iter()
                .filter(|p| **p == [0, 70, 139])
                .count()
                >= 60)
                .then_some(i)
        });
    let first = rows.next()?;
    let last = rows.next_back()?;
    (18..=26)
        .contains(&(last - first))
        .then_some(600 + ((first + last) / 2) as i32)
}
fn transfer(d: &Desktop, key: &str) -> Result {
    let target =
        d.db.with_file_name("citation-list-transfer-with-a-wrapped-bibliography-path.json");
    let tracked = d.db.with_file_name("references.json");
    let original = papers(&d.db)?;
    let before = fs::read(&tracked)?;
    let main = d.window()?;
    d.wait("library ready", || d.dark(500, 255, 42, 17, 80))?;
    let toolbar = d.toolbar_background()?;
    d.key(&["ctrl+shift+n"])?;
    d.wait("project inputs", || d.dark(514, 407, 222, 17, 80))?;
    d.type_text("Transfer")?;
    d.key(&["Tab"])?;
    d.copy(target.to_str().ok_or("target path")?)?;
    d.key(&["ctrl+a", "ctrl+v", "Return"])?;
    d.wait("empty project", || Ok(target.is_file()))?;
    d.wait(
        "dialog dismissed",
        || Ok(d.toolbar_background()? == toolbar),
    )?;
    d.wait("first record", || {
        d.key(&["ctrl+f", "Down", "ctrl+c"])?;
        Ok(d.clipboard()? == key)
    })?;
    d.click(1260, 31)?;
    d.wait("list editor action", || d.dark(1248, 292, 90, 14, 80))?;
    d.click(1280, 296)?;
    d.wait("list editor", || {
        Ok(d.window()? != main && d.dark(18, 125, 78, 18, 80)? && preview(d)?)
    })?;
    d.click(1390, 26)?;
    choose(d)?;
    site(d, 141)?;
    d.wait("two occurrences", || {
        Ok(d.dark(18, 187, 78, 18, 80)? && preview(d)?)
    })?;
    d.copy("untouched")?;
    let toolbar = d.toolbar_background()?;
    d.click(100, 833)?;
    let mut y = None;
    d.wait("project change preview", || {
        y = update_row(&d.pixels(910, 600, 110, 130)?);
        Ok(y.is_some())
    })?;
    if serde_json::from_slice::<Value>(&fs::read(&target)?)? != json!([]) {
        return Err("premature publication".into());
    }
    d.click(965, y.ok_or("no update button")?)?;
    d.wait("one distinct work", || {
        Ok(serde_json::from_slice::<Value>(&fs::read(&target)?)?
            .as_array()
            .is_some_and(|v| v.len() == 1))
    })?;
    d.wait_stable("list editor after transfer", || {
        if toolbar != d.toolbar_background()? || !preview(d)? {
            return Ok(None);
        }
        let status = d.pixels(16, 783, 280, 17)?;
        Ok(status
            .as_chunks::<3>()
            .0
            .iter()
            .any(|p| p[0].saturating_sub(p[2]) > 90)
            .then_some(status))
    })?;
    if fs::read(target)? != before
        || fs::read(tracked)? != before
        || d.clipboard()? != "untouched"
        || papers(&d.db)? != original
    {
        return Err("transfer modified original files or clipboard".into());
    }
    guard(d, &main, None)?;
    d.click(940, 497)?;
    d.wait("list editor closed", || Ok(d.window()? == main))
}
pub(crate) fn writing(d: &Desktop, key: &str) -> Result {
    d.start(Some(&d.db), |d| save(d, key))?;
    d.start(Some(&d.db), |d| reopen(d, &d.db, key, true))?;
    d.start(Some(&d.db), |d| transfer(d, key))
}
