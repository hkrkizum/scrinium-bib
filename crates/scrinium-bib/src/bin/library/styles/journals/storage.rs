//! Stage all writes before publishing them. A second window must reopen
//! a changed dictionary instead of overwriting the first window's edits.
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

use super::{
    Result,
    data::{Dictionary, Entry},
};

const LIMIT: u64 = 16 * 1024 * 1024;
const HEADER: &str = "title\tissn\taliases\tnlm\tiso\tcustom";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    version: u8,
    dictionary: Dictionary,
}

pub(super) fn path() -> PathBuf {
    crate::config::config_dir().join("journals.toml")
}

fn regular(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() && meta.len() <= LIMIT => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        _ => Err("bad-file"),
    }
}

fn read(path: &Path) -> Result<String> {
    let mut content = String::new();
    File::open(path)
        .map_err(|_| "read-error")?
        .take(LIMIT + 1)
        .read_to_string(&mut content)
        .map_err(|_| "read-error")?;
    if content.len() as u64 > LIMIT {
        return Err("bad-file");
    }
    Ok(content)
}

pub(super) fn load(path: &Path) -> Result<Dictionary> {
    if !regular(path)? {
        return Ok(Dictionary::default());
    }
    let settings: Settings = toml::from_str(&read(path)?).map_err(|_| "bad-config")?;
    if settings.version != 1 {
        return Err("bad-config");
    }
    settings.dictionary.check()?;
    Ok(settings.dictionary)
}

fn stage(parent: &Path, content: &str) -> Result<NamedTempFile> {
    if content.len() as u64 > LIMIT {
        return Err("bad-file");
    }
    let mut file = NamedTempFile::new_in(parent).map_err(|_| "write-error")?;
    file.write_all(content.as_bytes())
        .map_err(|_| "write-error")?;
    file.as_file().sync_all().map_err(|_| "write-error")?;
    Ok(file)
}

pub(super) fn save(path: &Path, before: &Dictionary, next: &Dictionary) -> Result<()> {
    next.check()?;
    let parent = path.parent().ok_or("write-error")?;
    fs::create_dir_all(parent).map_err(|_| "write-error")?;
    let lock_path = path.with_extension("lock");
    regular(&lock_path)?;
    let lock = File::options()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(lock_path)
        .map_err(|_| "write-error")?;
    lock.try_lock().map_err(|_| "stale")?;
    if &load(path)? != before {
        return Err("stale");
    }
    let text = toml::to_string(&Settings {
        version: 1,
        dictionary: next.clone(),
    })
    .map_err(|_| "write-error")?;
    stage(parent, &text)?
        .persist(path)
        .map_err(|_| "write-error")?;
    Ok(())
}

fn tsv(path: &Path) -> Result<()> {
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("tsv"))
    {
        Ok(())
    } else {
        Err("bad-extension")
    }
}

pub(super) fn import(path: &Path) -> Result<Vec<Entry>> {
    tsv(path)?;
    if !regular(path)? {
        return Err("read-error");
    }
    let text = read(path)?;
    let mut lines = text.trim_start_matches('\u{feff}').lines();
    if lines.next() != Some(HEADER) {
        return Err("bad-header");
    }
    let mut entries = Vec::new();
    for line in lines.filter(|line| !line.is_empty()) {
        let mut cells = line.split('\t');
        let values = std::array::from_fn(|_| cells.next().map(|cell| cell.trim().to_owned()));
        if cells.next().is_some() || values.iter().any(Option::is_none) {
            return Err("bad-header");
        }
        entries.push(Entry::from_columns(values.map(Option::unwrap_or_default)));
    }
    let batch = Dictionary {
        entries,
        ..Dictionary::default()
    };
    batch.check()?;
    Ok(batch.entries)
}

pub(super) fn export(path: &Path, dictionary: &Dictionary) -> Result<()> {
    tsv(path)?;
    dictionary.check()?;
    let mut text = format!("{HEADER}\n");
    for entry in &dictionary.entries {
        text.push_str(&entry.columns().join("\t"));
        text.push('\n');
    }
    stage(path.parent().ok_or("write-error")?, &text)?
        .persist_noclobber(path)
        .map_err(|e| {
            if e.error.kind() == std::io::ErrorKind::AlreadyExists {
                "exists"
            } else {
                "write-error"
            }
        })?;
    Ok(())
}
