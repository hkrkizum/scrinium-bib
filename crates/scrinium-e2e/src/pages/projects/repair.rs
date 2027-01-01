//! Simulate a publication made before stable citation IDs, then repair it in the UI.
use super::{ensure, first, isolated::Project, register, replace, restored, scan};
use crate::{driver::Desktop, environment::Result, pages::Work};
use rusqlite::{Connection, Error, ffi::SQLITE_CONSTRAINT_TRIGGER};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

fn legacy(catalog: &mut Value, data: &str, key: &str) -> Result<String> {
    let original = &catalog["projects"][0];
    ensure(
        original["keys"] == json!([key]) && data.matches(key).count() == 1,
        "Unexpected identity in original publication",
    )?;
    let text = data.replace(key, "forest");
    let project = &mut catalog["projects"][0];
    project["keys"] = json!(["forest"]);
    project["digest"] =
        Value::String(data_encoding::HEXLOWER.encode(&Sha256::digest(text.as_bytes())));
    Ok(text)
}

fn prepare(case: &Project, target: &Path, key: &str) -> Result<String> {
    let db = Connection::open(&case.db)?;
    match db.execute("UPDATE citation_ids SET token=randomblob(16)", []) {
        Err(Error::SqliteFailure(cause, _))
            if cause.extended_code.get() == SQLITE_CONSTRAINT_TRIGGER => {}
        Err(e) => return Err(e.into()),
        Ok(_) => return Err("SQLite accepted an identity change".into()),
    }
    let registry = case.registry()?.ok_or("missing project registry")?;
    let mut catalog = case.catalog()?;
    let text = legacy(&mut catalog, &fs::read_to_string(target)?, key)?;
    fs::write(registry, serde_json::to_vec(&catalog)?)?;
    fs::write(target, &text)?;
    Ok(text)
}

fn button(data: &[u8], short: bool) -> Option<i32> {
    let lines = data.as_chunks::<300>().0;
    let mut borders = Vec::new();
    // The primary button has a filled backdrop. A plain focus ring does not.
    let navy = [0, 70, 139].repeat(25);
    let wide = [0, 70, 139].repeat(69);
    let tint = [229, 236, 243].repeat(20);
    for (i, row) in lines.windows(3).enumerate() {
        if row[1].starts_with(&navy)
            && row[1].starts_with(&wide) != short
            && (row[0].starts_with(&tint) || row[2].starts_with(&tint))
        {
            borders.push(i + 1);
        }
    }
    let [a, b] = borders.as_slice() else {
        return None;
    };
    if !(19..=27).contains(&(b - a)) {
        return None;
    }
    Some(324 + i32::try_from((a + b) / 2).ok()?)
}

fn primary(d: &Desktop, label: &str, short: bool) -> Result<i32> {
    let mut position = None;
    d.wait(label, || {
        position = button(&d.pixels(517, 324, 100, 334)?, short);
        Ok(position.is_some())
    })?;
    position.ok_or_else(|| "missing preflight control".into())
}

fn text(d: &Desktop, label: &str, x: i32, y: i32, width: usize) -> Result {
    d.wait(label, || d.dark(x, y - 6, width, 12, 90))
}

fn submission(d: &Desktop, target: &Path) -> Result {
    let before = fs::read(target)?;
    let toolbar = d.toolbar_background()?;
    let move_away = || d.xdo(&["mousemove", "--window", &d.window()?, "300", "160"]);
    d.key(&["ctrl+shift+p"])?;
    d.ink("submission command palette", 492, 226, 185, 22)?;
    d.type_text("submission")?;
    d.key(&["Return"])?;
    d.click(524, primary(d, "submission preflight", false)?)?;
    move_away()?;
    d.click(614, primary(d, "submission check completed", true)?)?;
    d.wait("loaded repair row and recheck button", || {
        Ok(d.dark(440, 352, 48, 16, 100)? && d.dark(577, 697, 18, 14, 100)?)
    })?;
    d.click(585, 704)?;
    move_away()?;
    primary(d, "same submission checked again", true)?;
    d.key(&["Escape"])?;
    restored(d, &toolbar)?;
    ensure(
        fs::read(target)? == before,
        "Checking a submission changed the bibliography",
    )
}

fn approve(d: &Desktop, case: &Project, key: &str, target: &Path, before: &str) -> Result {
    first(d, key)?;
    d.click(1413, 846)?;
    text(d, "project tab for repair", 1360, 212, 62)?;
    d.click(1390, 244)?;
    d.click(660, primary(d, "preflight for repair", false)?)?;
    text(d, "stale binding", 440, 360, 62)?;
    d.click(482, 360)?;
    text(d, "empty lookup", 440, 676, 62)?;
    d.click(500, 275)?;
    replace(d, "cedar", false)?;
    d.click(1145, 275)?;
    text(d, "replacement candidate", 1098, 346, 64)?;
    d.click(1120, 346)?;
    text(d, "replacement decision", 445, 386, 62)?;
    d.click(464, 704)?;
    text(d, "final review", 1230, 800, 62)?;
    let catalog = case.catalog()?;
    let binding = &catalog["projects"][0]["bindings"];
    ensure(
        (binding.is_null() || binding == &json!({})) && fs::read_to_string(target)? == before,
        "Preview applied a repair without approval",
    )?;
    d.click(1250, 800)?;
    d.wait("published alias", || {
        Ok(case.catalog()?["projects"][0]["bindings"] == json!({"forest":key}))
    })?;
    primary(d, "automatic recheck after approval", true)?;
    d.key(&["Escape"])
}

/// Bind a legacy alias, confirm the publication and recheck it after restarting.
pub fn repair(d: &Desktop) -> Result {
    let case = Project::new(d, "repair")?;
    let target = case.folder.join("references.json");
    let source = case.folder.join("article.qmd");
    let original = b"---\nbibliography: references.json\n---\n\n[@forest, p. 3]\n";
    fs::write(&source, original)?;
    let key = case.create(d, Work("Original", "cedar"))?;
    case.reopen(d, |d| {
        first(d, &key)?;
        register(d, "Repair", &target)?;
        first(d, &key)?;
        d.key(&["ctrl+shift+c"])?;
        d.copied("publish original", &format!("[@{key}]"))
    })?;
    let before = prepare(&case, &target, &key)?;
    case.reopen(d, |d| approve(d, &case, &key, &target, &before))?;
    case.reopen(d, |d| {
        first(d, &key)?;
        d.key(&["ctrl+shift+c"])?;
        d.copied("alias after approved repair", "[@forest]")?;
        ensure(
            fs::read_to_string(&target)? == before && fs::read(&source)? == original,
            "Repair changed the source or duplicated a work",
        )?;
        submission(d, &target)?;
        text(d, "project tab after repair", 1360, 181, 62)?;
        d.click(1390, 181)?;
        text(d, "source recheck", 435, 367, 120)?;
        scan::start(d, "article.qmd")?;
        text(d, "rechecked citation", 535, 453, 144)?;
        scan::copy_row(d, 453, "forest")?;
        d.key(&["Escape"])
    })?;
    ensure(
        fs::read_to_string(&target)? == before && fs::read(&source)? == original,
        "Recheck changed the source or publication",
    )
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignore_focus_rings_and_incomplete_preflight_buttons() {
        let mut rgb = vec![255; 300 * 334];
        for y in [22, 43] {
            rgb[300 * y..300 * y + 225].copy_from_slice(&[0, 70, 139].repeat(75));
        }
        assert_eq!(button(&rgb, false), None);
        for y in [23, 42] {
            rgb[300 * y..300 * y + 60].copy_from_slice(&[229, 236, 243].repeat(20));
        }
        assert_eq!(button(&rgb, false), Some(356));
        assert_eq!(button(&rgb, true), None);
        rgb.truncate(300 * 43);
        assert_eq!(button(&rgb, false), None);
    }

    #[test]
    fn migration_requires_exactly_one_public_token() {
        let mut registry = json!({"projects":[{"keys":["public"]}]});
        assert!(legacy(&mut registry, "public public", "public").is_err());
        assert!(legacy(&mut registry, "public", "unknown").is_err());
        assert_eq!(
            legacy(&mut registry, "@public", "public").ok().as_deref(),
            Some("@forest")
        );
        assert_eq!(registry["projects"][0]["keys"], json!(["forest"]));
    }
}
