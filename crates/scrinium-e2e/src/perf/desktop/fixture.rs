//! A library with an indexed article, PDF and a publication refreshed on startup.
use crate::{
    driver::Desktop,
    environment::Result,
    fixtures::{citation_id, pdf::study, read_db},
    perf::{library_screen::seed, session::Session},
};
use rusqlite::{Connection, OpenFlags, params, types::Value as Cell};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

// The storage schema sentinel compares sqlite_schema.sql byte for byte.
const EXPORT_SCHEMA: &str = concat!(
    "CREATE TABLE scrinium_export_instance (\n",
    "    slot INTEGER PRIMARY KEY CHECK(slot = 1),\n",
    "    token BLOB NOT NULL CHECK(length(token) = 16)\n",
    ") STRICT",
);

fn digest(bytes: &[u8]) -> String {
    data_encoding::HEXLOWER.encode(&Sha256::digest(bytes))
}

pub(super) struct Fixture {
    pub book: PathBuf,
    pub key: String,
    pub creation: Value,
}

fn config(d: &Desktop) -> Result<&Path> {
    d.config
        .parent()
        .ok_or_else(|| "missing configuration directory".into())
}

pub(super) fn create(d: &Desktop) -> Result<Fixture> {
    let creation = d.start(None, |d| {
        // Confirm monocle layout after the window manager has mapped a client.
        d.key(&["alt+m"])?;
        Session::new(d.app_pid()?)?.sample()
    })?;
    seed(&d.db, 1)?;
    let data = study("120 participants");
    let path = d.home().join("study.pdf");
    fs::write(&path, &data)?;
    fs::write(
        d.home().join("trial.nbib"),
        "PMID- 10001\nTI  - Synthetic research article.\nDP  - 2024\nFAU - Sample, Taylor\n",
    )?;
    let mut db = Connection::open_with_flags(&d.db, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    let tx = db.transaction()?;
    let token: Vec<u8> = tx.query_row(
        "SELECT token FROM citation_ids WHERE work_id=1",
        [],
        |row| row.get(0),
    )?;
    let key = citation_id(&token)?;
    tx.execute(
        "INSERT INTO attachments(work_id,role,mode,name,path,sha256)
         SELECT id,'main','external','study.pdf',?,? FROM works",
        params![path.to_str().ok_or("invalid PDF path")?, digest(&data)],
    )?;
    tx.execute_batch(EXPORT_SCHEMA)?;
    tx.execute(
        "INSERT INTO scrinium_export_instance VALUES (1, zeroblob(16))",
        [],
    )?;
    tx.commit()?;
    let book = d.home().join("references.json");
    fs::write(&book, b"[]")?;
    let registry = config(d)?.join("exports");
    fs::create_dir_all(&registry)?;
    let name = digest(d.db.canonicalize()?.as_os_str().as_encoded_bytes());
    let catalog = json!([{"instance":"0".repeat(32),"path":book,"source":{"Fixed":[1]},
        "format":"csl_json","digest":digest(b"[]"),"keys":[]}]);
    fs::write(
        registry.join(format!("{name}.json")),
        serde_json::to_vec(&catalog)?,
    )?;
    Ok(Fixture {
        book,
        key,
        creation,
    })
}

type Files = BTreeMap<PathBuf, (SystemTime, Vec<u8>)>;

fn collect(root: &Path, files: &mut Files) -> Result {
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            collect(&path, files)?;
        } else if matches!(
            path.extension().and_then(|s| s.to_str()),
            Some("toml" | "json")
        ) {
            files.insert(
                path.clone(),
                (entry.metadata()?.modified()?, fs::read(path)?),
            );
        }
    }
    Ok(())
}

#[derive(PartialEq)]
pub(super) struct State {
    tables: Vec<Vec<Vec<Cell>>>,
    files: Files,
}

pub(super) fn state(d: &Desktop, book: &Path) -> Result<State> {
    let db = read_db(&d.db)?;
    let quick: String = db.query_row("PRAGMA quick_check", [], |row| row.get(0))?;
    if quick != "ok" || db.prepare("PRAGMA foreign_key_check")?.exists([])? {
        return Err("Inconsistent library".into());
    }
    let mut tables = vec![];
    for name in ["works", "authors", "attachments"] {
        let mut stmt = db.prepare(&format!("SELECT * FROM {name} ORDER BY 1"))?;
        let width = stmt.column_count();
        let rows = stmt.query_map([], |row| {
            (0..width)
                .map(|i| row.get(i))
                .collect::<rusqlite::Result<Vec<_>>>()
        })?;
        tables.push(rows.collect::<rusqlite::Result<_>>()?);
    }
    let mut files = BTreeMap::new();
    files.insert(
        book.to_owned(),
        (fs::metadata(book)?.modified()?, fs::read(book)?),
    );
    collect(config(d)?, &mut files)?;
    Ok(State { tables, files })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_export_schema_including_whitespace() -> Result {
        let db = Connection::open_in_memory()?;
        db.execute_batch(EXPORT_SCHEMA)?;
        let sql: String = db.query_row(
            "SELECT sql FROM sqlite_schema WHERE name='scrinium_export_instance'",
            [],
            |row| row.get(0),
        )?;
        assert_eq!(
            digest(sql.as_bytes()),
            "a2baa086a4c6068260d8f09eb94e326020bea7ee52115d652e921050eea63058"
        );
        Ok(())
    }
}
