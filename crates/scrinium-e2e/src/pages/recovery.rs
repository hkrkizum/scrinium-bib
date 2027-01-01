//! Backup preflight, restoration and isolation of automatic publication.
use super::{library, writing};
use crate::{
    driver::Desktop,
    environment::Result,
    fixtures::{citation_id, read_db},
};
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

fn records(path: &Path) -> Result<Vec<(String, String, String)>> {
    let db = read_db(path)?;
    let integrity = db
        .prepare("PRAGMA integrity_check")?
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if integrity != ["ok"] || db.prepare("PRAGMA foreign_key_check")?.exists([])? {
        return Err(format!("DB integrity: {}", path.display()).into());
    }
    let mut statement=db.prepare("SELECT w.title,w.citation_key,c.token FROM works w LEFT JOIN citation_ids c ON c.work_id=w.id ORDER BY w.id")?;
    let mut rows = statement.query([])?;
    let mut out = vec![];
    while let Some(row) = rows.next()? {
        out.push((
            row.get(0)?,
            row.get(1)?,
            citation_id(&row.get::<_, Vec<u8>>(2)?)?,
        ));
    }
    Ok(out)
}

fn copy_path(d: &Desktop, y: i32, path: &Path) -> Result {
    d.wait("copy backup location", || {
        d.copy("pending")?;
        d.click(1535, y)?;
        Ok(d.clipboard()? == path.to_str().ok_or("path")?)
    })
}
fn open(d: &Desktop) -> Result<String> {
    let parent = d.window()?;
    d.click(428, 32)?;
    d.wait("backup window", || Ok(d.window()? != parent))?;
    copy_path(d, 78, &d.db)?;
    d.ink("history", 182, 124, 90, 15)?;
    Ok(parent)
}
fn close(d: &Desktop, main: &str) -> Result {
    d.key(&["Escape"])?;
    d.wait("parent restored", || Ok(d.window()? == main))
}
fn enabled(d: &Desktop) -> Result<bool> {
    d.dark(1473, 816, 5, 5, 40)
}
fn enter(d: &Desktop, y: i32, path: &Path) -> Result {
    let text = path.to_str().ok_or("path")?;
    d.wait("backup wizard path", || {
        if !enabled(d)? {
            return Ok(false);
        }
        d.click(300, y)?;
        d.copy(text)?;
        d.key(&["ctrl+a", "ctrl+v", "ctrl+a"])?;
        d.copy("pending")?;
        d.key(&["ctrl+c"])?;
        Ok(d.clipboard()? == text)
    })
}
fn rejected(d: &Desktop) -> Result<bool> {
    Ok(d.pixels(20, 805, 225, 30)?
        .as_chunks::<3>()
        .0
        .iter()
        .any(|p| p[0].saturating_sub(p[2]) > 75))
}
fn preflight(d: &Desktop, y: i32, result: &Path, commit: bool) -> Result {
    d.click(1440, 819)?;
    d.wait("preflight summary", || {
        Ok(d.varied(32, y, 280, 65)? && enabled(d)?)
    })?;
    if result.exists() {
        return Err("unconfirmed output".into());
    }
    if commit {
        d.click(1440, 819)?;
        d.wait("completed backup or restore", || {
            Ok(result.is_file() && d.varied(20, 805, 225, 30)? && enabled(d)? && !rejected(d)?)
        })?;
    }
    Ok(())
}
fn metadata(path: &Path, works: usize) -> Result {
    let release: toml::Value = toml::from_str(include_str!("../../../../dist-workspace.toml"))?;
    let version = release["package"]["version"]
        .as_str()
        .ok_or("release version")?;
    if !fs::read_to_string(path.join("README.html"))?
        .replace('\u{3000}', " ")
        .contains(&format!("Scrinium Bib {version} "))
    {
        return Err("wrong catalog version".into());
    }
    let manifest: Value = serde_json::from_slice(&fs::read(path.join("manifest.json"))?)?;
    let stats = &manifest["stats"];
    if stats["automatic"] != false || stats["partial"] != false || stats["works"] != works {
        return Err(format!("unexpected stats: {stats}").into());
    }
    Ok(())
}

pub(crate) fn recovery(d: &Desktop) -> Result {
    let pdf = b"%PDF-1.4\n%Scrinium fixture\n%%EOF\n";
    let files = d.db.with_extension("sqlite3.files");
    fs::create_dir_all(&files)?;
    let name = format!("pdf-{}.pdf", "a".repeat(24));
    fs::write(files.join(&name), pdf)?;
    Connection::open_with_flags(&d.db,OpenFlags::SQLITE_OPEN_READ_WRITE)?.execute(
        "INSERT INTO attachments(work_id,role,mode,name,path,sha256) SELECT min(id),'main','managed','paper.pdf',?,? FROM works",
        [name,data_encoding::HEXLOWER.encode(&Sha256::digest(pdf))])?;
    let expected = records(&d.db)?;
    let [(_, _, first), (_, _, second), ..] = expected.as_slice() else {
        return Err("recovery needs saved references".into());
    };
    let snapshot = d.home().join("snapshot");
    let restored = d.home().join("restored");
    fs::create_dir(&restored)?;
    let recovered = restored.join("library.sqlite3");
    d.start(Some(&d.db), |d| {
        let main = open(d)?;
        let cancelled = d.home().join("cancelled-backup");
        enter(d, 303, &cancelled)?;
        preflight(d, 420, &cancelled, false)?;
        close(d, &main)?;
        if cancelled.exists() {
            return Err("cancelled backup exists".into());
        }
        open(d)?;
        enter(d, 303, &snapshot)?;
        preflight(d, 420, &snapshot.join("manifest.json"), true)?;
        copy_path(d, 134, &snapshot)?;
        close(d, &main)?;
        metadata(&snapshot, expected.len())?;
        open(d)?;
        d.click(188, 34)?;
        enter(d, 303, &snapshot)?;
        enter(d, 391, d.home())?;
        d.click(1440, 819)?;
        d.wait("nonempty destination rejected", || rejected(d))?;
        enter(d, 391, &restored)?;
        preflight(d, 550, &recovered, true)?;
        close(d, &main)
    })?;
    for path in [&d.db, &snapshot.join("library.sqlite3"), &recovered] {
        if records(path)? != expected {
            return Err("reference records changed".into());
        }
        let marker = read_db(path)?
            .prepare("SELECT 1 FROM sqlite_schema WHERE name='scrinium_export_instance'")?
            .exists([])?;
        if marker != (path == &d.db) {
            return Err("export marker must stay local".into());
        }
    }
    d.start(Some(&recovered), |d| {
        d.copy("unselected")?;
        d.wait("recovered first citation", || {
            d.click(540, 266)?;
            d.key(&["ctrl+c"])?;
            Ok(d.clipboard()? == *first)
        })
    })?;
    // All sources live inside the disposable profile. Make fallback reads impossible.
    let originals = [d.db.clone(), d.db.with_extension("toml"), files];
    for path in &originals {
        fs::rename(path, path.with_added_extension("offline"))?;
    }
    let attachment: String =
        read_db(&recovered)?.query_row("SELECT path FROM attachments", [], |r| r.get(0))?;
    if fs::read(restored.join("library.sqlite3.files").join(attachment))? != pdf {
        return Err("restored PDF differs".into());
    }
    d.start(Some(&recovered), |d| library::reopen(d, first, second))?;
    d.start(Some(&recovered), |d| {
        writing::reopen(d, &recovered, first, false)
    })?;
    if fs::read(restored.join("references.json"))? != fs::read(d.home().join("references.json"))? {
        return Err("restored export differs".into());
    }
    for path in &originals {
        fs::rename(path.with_added_extension("offline"), path)?;
    }
    Ok(())
}
pub(crate) fn updates(d: &Desktop) -> Result {
    let file = d.home().join("references.json");
    let recovered = d.home().join("restored/references.json");
    let before = fs::read(&recovered)?;
    if writing::exports(d)? != 1 || fs::read(&file)? != before {
        return Err("unexpected registration after restore".into());
    }
    let count = Connection::open_with_flags(&d.db, OpenFlags::SQLITE_OPEN_READ_WRITE)?.execute(
        "UPDATE works SET title='revised' WHERE citation_key='ridge'",
        [],
    )?;
    if count != 1 {
        return Err("wrong update count".into());
    }
    d.start(Some(&d.db), |d| {
        d.wait("tracked export refreshed", || {
            Ok(serde_json::from_slice::<Value>(&fs::read(&file)?)?[0]["title"] == "revised")
        })
    })?;
    if fs::read(recovered)? != before {
        return Err("updated unregistered export".into());
    }
    Ok(())
}
