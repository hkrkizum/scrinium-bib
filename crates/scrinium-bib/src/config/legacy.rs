//! Read settings from the pre-TOML format without constructing a window.
use super::{MIN_LEFT, MIN_RIGHT, SavedColumn, SavedEditor, SavedList, editor, legacy_text};
use reference_domain::ReferenceKind;
use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
};

const MAGIC: &str = "scrinium-list-v2";

pub(crate) fn list_path(db: &Path) -> PathBuf {
    let mut name = db.as_os_str().to_owned();
    name.push(".list-settings");
    name.into()
}

pub(crate) fn list(db: &Path) -> io::Result<Option<SavedList>> {
    let Some(text) = legacy_text(&list_path(db), 4096)? else {
        return Ok(None);
    };
    let mut list = parse(&text).ok_or(io::ErrorKind::InvalidData)?;
    list.columns = list
        .resolved_columns()
        .ok_or(io::ErrorKind::InvalidData)?
        .iter()
        .map(SavedColumn::from)
        .collect();
    list.left = list.left.max(MIN_LEFT);
    list.right = list.right.max(MIN_RIGHT);
    Ok(Some(list))
}

fn parse(text: &str) -> Option<SavedList> {
    let mut words = text.split_whitespace();
    let version = words.next()?;
    let left = words.next()?.parse().ok()?;
    let right = words.next()?.parse().ok()?;
    let (left_collapsed, right_collapsed) = match version {
        "scrinium-list-v1" => (false, false),
        MAGIC => (words.next()?.parse().ok()?, words.next()?.parse().ok()?),
        _ => return None,
    };
    let mut columns = Vec::new();
    while let Some(name) = words.next() {
        columns.push(SavedColumn {
            name: name.into(),
            width: words.next()?.parse().ok()?,
            visible: words.next()?.parse().ok()?,
        });
    }
    Some(SavedList {
        left,
        right,
        left_collapsed,
        right_collapsed,
        collection_order: Vec::new(),
        tag_order: Vec::new(),
        columns,
    })
}

pub(crate) fn editor_path(db: &Path) -> PathBuf {
    let mut name = db.as_os_str().to_owned();
    name.push(".editor-settings");
    name.into()
}

pub(crate) fn editor(db: &Path) -> io::Result<Option<BTreeMap<String, SavedEditor>>> {
    let Some(text) = legacy_text(&editor_path(db), 1024 * 1024)? else {
        return Ok(None);
    };
    let mut editor = BTreeMap::new();
    let bad = io::ErrorKind::InvalidData;
    for line in text.lines() {
        let mut parts = line.split('\t');
        let code = parts.next().ok_or(bad)?;
        let kind = ReferenceKind::from_code(code).ok_or(bad)?;
        let saved = SavedEditor {
            collapsed: parts.next().ok_or(bad)?.parse().map_err(|_| bad)?,
            show_empty: parts.next().ok_or(bad)?.parse().map_err(|_| bad)?,
            fields: parts.map(String::from).collect(),
        };
        let layout = editor::Layout::restore(kind, &saved).ok_or(bad)?;
        if editor.insert(code.into(), layout.saved()).is_some() {
            return Err(bad.into());
        }
    }
    Ok(Some(editor))
}
