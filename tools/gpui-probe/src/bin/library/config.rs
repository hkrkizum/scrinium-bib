//! Portable per-library settings are independent of machine preferences.
mod model;
#[cfg(test)]
mod tests;

pub(crate) use self::model::*;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};

// Concurrent import windows and settings dialogs must not lose one another's
// changes when writing the same library file.
static SAVING: Mutex<()> = Mutex::new(());
const MAX_BYTES: u64 = 8 * 1024 * 1024;

fn invalid() -> io::Error {
    io::ErrorKind::InvalidData.into()
}

pub(crate) fn config_dir() -> PathBuf {
    std::env::var_os("SCRINIUM_CONFIG_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| dirs::config_dir().unwrap_or_default().join("Scrinium"))
}

pub(crate) fn default_root() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(config_dir)
        .join("Scrinium")
        .join("Libraries")
}

pub(crate) fn legacy_text(path: &Path, limit: u64) -> io::Result<Option<String>> {
    match path.symlink_metadata() {
        Ok(meta) if meta.is_file() && meta.len() <= limit => fs::read_to_string(path).map(Some),
        Ok(_) => Err(invalid()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

pub(crate) fn library_path(db: &Path) -> PathBuf {
    if db.file_name().is_some_and(|v| v == "library.sqlite3") {
        return db.with_file_name("library.toml");
    }
    let mut path = db.as_os_str().to_owned();
    path.push(".library.toml");
    path.into()
}

fn read<T: DeserializeOwned>(path: &Path) -> io::Result<T> {
    let meta = path.symlink_metadata()?;
    if !meta.is_file() || meta.len() > MAX_BYTES {
        return Err(invalid());
    }
    toml::from_str(&fs::read_to_string(path)?).map_err(|_| invalid())
}

fn load<T: DeserializeOwned + Default>(path: &Path) -> io::Result<T> {
    match read(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(T::default()),
        result => result,
    }
}

fn stage(path: &Path, value: &impl Serialize) -> io::Result<tempfile::NamedTempFile> {
    let text = toml::to_string_pretty(value).map_err(|_| invalid())?;
    if text.len() as u64 > MAX_BYTES {
        return Err(invalid());
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(text.as_bytes())?;
    temp.as_file().sync_all()?;
    Ok(temp)
}

pub(crate) fn app() -> io::Result<AppConfig> {
    let app: AppConfig = load(&config_dir().join("config.toml"))?;
    app.validate()?;
    Ok(app)
}

pub(crate) fn library(db: &Path) -> io::Result<LibraryConfig> {
    let lib: LibraryConfig = load(&library_path(db))?;
    lib.validate()?;
    Ok(lib)
}

pub(crate) fn update_library(
    db: &Path,
    change: impl FnOnce(&mut LibraryConfig) -> io::Result<()>,
) -> io::Result<()> {
    let _guard = SAVING.lock().map_err(|_| invalid())?;
    let path = library_path(db);
    let mut value = library(db)?;
    change(&mut value)?;
    value.validate()?;
    stage(&path, &value)?.persist(path)?;
    Ok(())
}

// Only migrate readable settings. The original files remain available to
// earlier releases, and future formats are never overwritten.
pub(crate) fn migrate(db: &Path) -> io::Result<()> {
    let old = library(db)?;
    let list = if old.list.is_none() {
        crate::layout::Layout::legacy(db)?
    } else {
        None
    };
    let editor = if old.editor.is_empty() {
        crate::editor_settings::EditorSettings::legacy(db)?
    } else {
        None
    };
    if list.is_none() && editor.is_none() {
        return Ok(());
    }
    update_library(db, |settings| {
        if settings.list.is_none() {
            settings.list = list;
        }
        if settings.editor.is_empty()
            && let Some(fields) = editor
        {
            settings.editor = fields;
        }
        Ok(())
    })
}

pub(crate) fn save(db: &Path, mut next: Preferences) -> io::Result<Preferences> {
    let _guard = SAVING.lock().map_err(|_| invalid())?;
    next.library.inherit_data(library(db)?);
    next.validate()?;
    let dir = config_dir();
    fs::create_dir_all(&dir)?;
    save_pair(&dir, db, &next)?;
    Ok(next)
}

fn save_pair(dir: &Path, db: &Path, next: &Preferences) -> io::Result<()> {
    let app_file = dir.join("config.toml");
    let library_file = library_path(db);
    let old: AppConfig = load(&app_file)?;
    old.validate()?;
    let app = stage(&app_file, &next.app)?;
    let scoped = stage(&library_file, &next.library)?;
    let previous = app_file
        .try_exists()?
        .then(|| stage(&app_file, &old))
        .transpose()?;
    app.persist(&app_file)?;
    if let Err(error) = scoped.persist(&library_file) {
        if let Some(backup) = previous {
            backup.persist(app_file)?;
        } else {
            fs::remove_file(app_file)?;
        }
        return Err(error.error);
    }
    Ok(())
}

pub(crate) fn export(path: &Path, prefs: &Preferences) -> io::Result<()> {
    let mut clean = prefs.clone();
    clean.library.inherit_data(LibraryConfig::default());
    clean.validate()?;
    stage(path, &clean)?.persist_noclobber(path)?;
    Ok(())
}

pub(crate) fn import(path: &Path) -> io::Result<Preferences> {
    let mut prefs: Preferences = read(path)?;
    prefs.library.inherit_data(LibraryConfig::default());
    prefs.validate()?;
    Ok(prefs)
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct State {
    recent: Vec<PathBuf>,
}
impl State {
    fn remember(&mut self, db: PathBuf, limit: usize) {
        self.recent.retain(|p| p != &db);
        self.recent.insert(0, db);
        self.recent.truncate(limit);
    }
}

pub(crate) fn recent() -> Vec<PathBuf> {
    let mut state: State = load(&config_dir().join("state.toml")).unwrap_or_default();
    state.recent.retain(|p| p.is_absolute());
    state
        .recent
        .truncate(app().unwrap_or_default().recent_limit);
    state.recent
}

pub(crate) fn remember(db: &Path) -> io::Result<()> {
    let _guard = SAVING.lock().map_err(|_| invalid())?;
    let dir = config_dir();
    fs::create_dir_all(&dir)?;
    let file = dir.join("state.toml");
    let mut state: State = load(&file)?;
    state.remember(std::path::absolute(db)?, app()?.recent_limit);
    stage(&file, &state)?.persist(file)?;
    Ok(())
}
