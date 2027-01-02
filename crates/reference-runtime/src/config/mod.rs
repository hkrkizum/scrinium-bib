//! Portable per-library settings are independent of machine preferences.
pub mod changes;
pub mod layout;
pub mod legacy;
mod validation;
pub use self::validation::absolute;
use self::validation::invalid;
pub mod shortcuts;
#[cfg(test)]
mod tests;

pub use crate::policy::*;
use reference_citation::validation::valid_id;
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

pub fn config_dir() -> PathBuf {
    std::env::var_os("SCRINIUM_CONFIG_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| dirs::config_dir().unwrap_or_default().join("Scrinium"))
}

pub fn default_root() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(config_dir)
        .join("Scrinium")
        .join("Libraries")
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            config_version: 1,
            default_directory: default_root(),
            open_last_library: true,
            recent_limit: 10,
            font_family: String::new(),
            theme: Mode::default(),
            language: Language::default(),
            font_size: 14,
            row_height: 32,
            paged: false,
            default_sort: "registration".into(),
            search_field: "title".into(),
            notifications: true,
            import_threshold_seconds: 2,
            external_viewer: false,
            style_favorites: Vec::new(),
            backup: BackupConfig::default(),
        }
    }
}

pub fn legacy_text(path: &Path, limit: u64) -> io::Result<Option<String>> {
    match path.symlink_metadata() {
        Ok(meta) if meta.is_file() && meta.len() <= limit => fs::read_to_string(path).map(Some),
        Ok(_) => Err(invalid()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

pub fn library_path(db: &Path) -> PathBuf {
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
    stage_text(path, &text)
}

fn stage_text(path: &Path, text: &str) -> io::Result<tempfile::NamedTempFile> {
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

pub fn app() -> io::Result<AppConfig> {
    app_in(&config_dir())
}

fn app_in(dir: &Path) -> io::Result<AppConfig> {
    recover_settings(dir)?;
    let app: AppConfig = load(&dir.join("config.toml"))?;
    app.validate()?;
    Ok(app)
}

pub fn library(db: &Path) -> io::Result<LibraryConfig> {
    let lib: LibraryConfig = load(&library_path(db))?;
    lib.validate()?;
    Ok(lib)
}

// Old releases reject unfamiliar tables. Preserve the unmodified source,
// including user comments, before the first write using these tables.
fn preserve_settings(path: &Path, suffix: &str) -> io::Result<()> {
    let Some(source) = legacy_text(path, MAX_BYTES)? else {
        return Ok(());
    };
    let parent = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut copy = tempfile::NamedTempFile::new_in(parent)?;
    copy.write_all(source.as_bytes())?;
    copy.as_file().sync_all()?;
    for index in 0..1000 {
        let mut dest = path.as_os_str().to_owned();
        dest.push(suffix);
        if index != 0 {
            dest.push(format!(".{index}"));
        }
        match copy.persist_noclobber(dest) {
            Ok(_) => return Ok(()),
            Err(err) if err.error.kind() == io::ErrorKind::AlreadyExists => copy = err.file,
            Err(err) => return Err(err.error),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

// The settings file itself is replaced atomically. Lock a stable sibling
// through read, validation and both renames, including any rollback.
// Leave the file in place so another process cannot lock a different inode.
fn lock_settings(path: &Path) -> io::Result<fs::File> {
    settings_lock(path, true)
}

fn settings_lock(path: &Path, create: bool) -> io::Result<fs::File> {
    let mut path = path.as_os_str().to_owned();
    path.push(".lock");
    match fs::symlink_metadata(&path) {
        Ok(info) if !info.is_file() => return Err(invalid()),
        Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
        _ => {}
    }
    let lock = fs::File::options()
        .create(create)
        .truncate(false)
        .write(true)
        .open(path)?;
    lock.try_lock()?;
    Ok(lock)
}

const PENDING: &str = ".settings.pending.toml";

// A journal lives in the app directory only. Recovery may restore config.toml
// in this directory, never write settings to a path taken from the journal.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SettingsJournal {
    previous: Option<String>,
    next: String,
    library: PathBuf,
    library_before: Option<String>,
    library_after: String,
}

fn fingerprint(path: &Path) -> io::Result<Option<String>> {
    use sha2::{Digest, Sha256};
    Ok(legacy_text(path, MAX_BYTES)?.map(|text| {
        Sha256::digest(text.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }))
}

impl SettingsJournal {
    fn prepare(
        dir: &Path,
        library: &Path,
        app: &tempfile::NamedTempFile,
        scoped: &tempfile::NamedTempFile,
    ) -> io::Result<Self> {
        let state = Self {
            previous: legacy_text(&dir.join("config.toml"), MAX_BYTES)?,
            next: fingerprint(app.path())?.ok_or_else(invalid)?,
            library: std::path::absolute(library)?,
            library_before: fingerprint(library)?,
            library_after: fingerprint(scoped.path())?.ok_or_else(invalid)?,
        };
        let journal = dir.join(PENDING);
        stage(&journal, &state)?.persist_noclobber(&journal)?;
        Ok(state)
    }

    fn rollback(&self, app: &Path) -> io::Result<()> {
        if let Some(text) = &self.previous {
            let original: AppConfig = toml::from_str(text).map_err(|_| invalid())?;
            original.validate()?;
            stage_text(app, text)?.persist(app)?;
        } else {
            fs::remove_file(app)?;
        }
        Ok(())
    }
}

fn recover_settings(dir: &Path) -> io::Result<()> {
    let journal = dir.join(PENDING);
    match journal.symlink_metadata() {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
        Ok(info) if !info.is_file() => return Err(invalid()),
        Ok(_) => {}
    }
    let app = dir.join("config.toml");
    let _device = lock_settings(&app)?;
    let state: SettingsJournal = match read(&journal) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        result => result?,
    };
    // The first rename never happened, or rollback completed before exit.
    if legacy_text(&app, MAX_BYTES)? == state.previous {
        return fs::remove_file(journal);
    }
    if fingerprint(&app)?.as_ref() != Some(&state.next)
        || !state.library.is_absolute()
        || !state
            .library
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|name| name == "library.toml" || name.ends_with(".library.toml"))
    {
        return Err(invalid());
    }
    // Never recreate a missing library directory or its lock. Keep ambiguous
    // pairs intact rather than undoing another editor's independent save.
    let _library = settings_lock(&state.library, false)?;
    let current = fingerprint(&state.library)?;
    if current.as_ref() != Some(&state.library_after) {
        if current != state.library_before {
            return Err(invalid());
        }
        state.rollback(&app)?;
    }
    fs::remove_file(journal)
}

pub fn update_library(
    db: &Path,
    change: impl FnOnce(&mut LibraryConfig) -> io::Result<()>,
) -> io::Result<()> {
    update(db, |value| {
        let before = value.clone();
        change(value)?;
        Ok(!before.same_sources(value))
    })
}

// The boolean is the effect on bibliography sources. Narrow operations such
// as saving geometry can prove no effect without copying the whole catalog.
fn update(
    db: &Path,
    change: impl FnOnce(&mut LibraryConfig) -> io::Result<bool>,
) -> io::Result<()> {
    let _guard = SAVING.lock().map_err(|_| invalid())?;
    let path = library_path(db);
    let _file = lock_settings(&path)?;
    let mut value = library(db)?;
    let legacy = value.views.is_empty() && value.papers.is_empty();
    let sorted = value.uses_order(order::column);
    let multiple = value.uses_order(order::multiple);
    let sidebar = value.list.as_ref().is_some_and(SavedList::custom_sidebar);
    let bound = value.has_source_ids();
    let changed = change(&mut value)?;
    value.validate()?;
    let staged = stage(&path, &value)?;
    if !multiple && value.uses_order(order::multiple) {
        preserve_settings(&path, ".before-multi-sort")?;
    } else if legacy && (!value.views.is_empty() || !value.papers.is_empty()) {
        preserve_settings(&path, ".before-writing")?;
    } else if !sorted && value.uses_order(order::column) {
        preserve_settings(&path, ".before-column-sort")?;
    } else if !bound && value.has_source_ids() {
        preserve_settings(&path, ".before-source-ids")?;
    } else if !sidebar && value.list.as_ref().is_some_and(SavedList::custom_sidebar) {
        preserve_settings(&path, ".before-sidebar-order")?;
    }
    staged.persist(path)?;
    if changed {
        changes::changed(db);
    }
    Ok(())
}

/// Persist only the library's chosen style, never a transient preview.
pub fn set_default_style(
    db: &Path,
    id: &str,
    revision: &str,
    locale: &str,
    title: &str,
) -> io::Result<()> {
    update_library(db, |library| {
        library.style_id = id.into();
        library.style_revision = revision.into();
        library.style_locale = locale.into();
        library.style_title = title.into();
        Ok(())
    })
}

/// Mark or unmark a style without modifying installed files or any library.
pub fn set_style_favorite(id: &str, favorite: bool) -> io::Result<()> {
    favorite_in(&config_dir(), id, favorite)
}

fn favorite_in(dir: &Path, id: &str, favorite: bool) -> io::Result<()> {
    if !valid_id(id) {
        return Err(invalid());
    }
    let _guard = SAVING.lock().map_err(|_| invalid())?;
    recover_settings(dir)?;
    fs::create_dir_all(dir)?;
    let path = dir.join("config.toml");
    let _file = lock_settings(&path)?;
    let mut value = app_in(dir)?;
    if value.style_favorites.iter().any(|item| item == id) == favorite {
        return Ok(());
    }
    if favorite {
        value.style_favorites.push(id.into());
    } else {
        value.style_favorites.retain(|item| item != id);
    }
    stage(&path, &value)?.persist(path)?;
    Ok(())
}

// Only migrate readable settings. The original files remain available to
// earlier releases, and future formats are never overwritten.
pub fn migrate(db: &Path) -> io::Result<()> {
    // Modern libraries have no legacy files. Avoid parsing the entire
    // portable settings file a second time just to learn that fact.
    if !legacy::list_path(db).try_exists()? && !legacy::editor_path(db).try_exists()? {
        return Ok(());
    }
    let old = library(db)?;
    let list = if old.list.is_none() {
        legacy::list(db)?
    } else {
        None
    };
    let editor = if old.editor.is_empty() {
        legacy::editor(db)?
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

/// Refresh the settings dialog from disk, including application preferences
/// shared with other windows and libraries. Keep bulky named data out of drafts.
pub fn settings(db: &Path) -> io::Result<Preferences> {
    settings_in(&config_dir(), db)
}

fn settings_in(dir: &Path, db: &Path) -> io::Result<Preferences> {
    Ok(Preferences {
        app: app_in(dir)?,
        library: library(db)?.for_window(),
    })
}

pub fn save(db: &Path, shown: &Preferences, next: Preferences) -> io::Result<Preferences> {
    save_in(&config_dir(), db, shown, next)
}

fn save_in(
    dir: &Path,
    db: &Path,
    shown: &Preferences,
    mut next: Preferences,
) -> io::Result<Preferences> {
    let _guard = SAVING.lock().map_err(|_| invalid())?;
    recover_settings(dir)?;
    let library_file = library_path(db);
    let _library = lock_settings(&library_file)?;
    fs::create_dir_all(dir)?;
    let app_file = dir.join("config.toml");
    let _app = lock_settings(&app_file)?;
    let old = app_in(dir)?;
    let current = library(db)?;
    // Only the policy edited by this dialog can become stale. Favorites,
    // style choices, named data and layouts have independent writers.
    let mut expected = shown.app.clone();
    expected.style_favorites.clone_from(&old.style_favorites);
    if old != expected || !current.same_policy(&shown.library) {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    next.app.style_favorites.clone_from(&old.style_favorites);
    next.library.inherit_data(current);
    next.validate()?;
    let app = stage(&app_file, &next.app)?;
    let scoped = stage(&library_file, &next.library)?;
    if !order::multiple(old.sort()) && order::multiple(next.app.sort()) {
        preserve_settings(&app_file, ".before-multi-sort")?;
    } else if !order::column(old.sort()) && order::column(next.app.sort()) {
        preserve_settings(&app_file, ".before-column-sort")?;
    } else if old.theme.is_light() && !next.app.theme.is_light() {
        preserve_settings(&app_file, ".before-theme")?;
    }
    if old.language.is_japanese() && !next.app.language.is_japanese() {
        preserve_settings(&app_file, ".before-language")?;
    }
    let journal = SettingsJournal::prepare(dir, &library_file, &app, &scoped)?;
    app.persist(&app_file)?;
    #[cfg(test)]
    crate::interruption::stop_at("app");
    if let Err(error) = scoped.persist(&library_file) {
        journal.rollback(&app_file)?;
        fs::remove_file(dir.join(PENDING))?;
        return Err(error.error);
    }
    // Both files are committed. An interrupted cleanup is idempotent.
    #[cfg(test)]
    crate::interruption::stop_at("library");
    let _ = fs::remove_file(dir.join(PENDING));
    Ok(next)
}

pub fn export(path: &Path, prefs: &Preferences) -> io::Result<()> {
    let mut clean = prefs.clone();
    clean.app.style_favorites.clear();
    clean.library.inherit_data(LibraryConfig::default());
    clean.validate()?;
    stage(path, &clean)?.persist_noclobber(path)?;
    Ok(())
}

pub fn import(path: &Path) -> io::Result<Preferences> {
    let mut prefs: Preferences = read(path)?;
    prefs.app.style_favorites.clear();
    prefs.library.inherit_data(LibraryConfig::default());
    prefs.validate()?;
    Ok(prefs)
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct State {
    recent: Vec<PathBuf>,
    #[serde(default)]
    recent_styles: Vec<String>,
}
impl State {
    fn remember(&mut self, db: PathBuf, limit: usize) {
        self.recent.retain(|p| p != &db);
        self.recent.insert(0, db);
        self.recent.truncate(limit);
    }
}

pub fn recent() -> Vec<PathBuf> {
    let mut state: State = load(&config_dir().join("state.toml")).unwrap_or_default();
    state.recent.retain(|p| p.is_absolute());
    state
        .recent
        .truncate(app().unwrap_or_default().recent_limit);
    state.recent
}

pub fn remember(db: &Path) -> io::Result<()> {
    update_state(&config_dir(), |state| {
        state.remember(std::path::absolute(db)?, app()?.recent_limit);
        Ok(())
    })
}

const STYLE_LIMIT: usize = 10;

/// Most recent output styles on this device, newest first.
pub fn recent_styles() -> Vec<String> {
    let mut state: State = load(&config_dir().join("state.toml")).unwrap_or_default();
    state.recent_styles.retain(|id| valid_id(id));
    state.recent_styles.truncate(STYLE_LIMIT);
    state.recent_styles
}

/// Remember the style used for a successful output, never its bibliography.
pub fn remember_style(id: &str) -> io::Result<()> {
    remember_style_in(&config_dir(), id)
}

fn remember_style_in(dir: &Path, id: &str) -> io::Result<()> {
    if !valid_id(id) {
        return Err(invalid());
    }
    update_state(dir, |state| {
        state.recent_styles.retain(|existing| existing != id);
        state.recent_styles.insert(0, id.into());
        state.recent_styles.truncate(STYLE_LIMIT);
        Ok(())
    })
}

fn update_state(dir: &Path, change: impl FnOnce(&mut State) -> io::Result<()>) -> io::Result<()> {
    let _guard = SAVING.lock().map_err(|_| invalid())?;
    fs::create_dir_all(dir)?;
    let file = dir.join("state.toml");
    let mut state: State = load(&file)?;
    change(&mut state)?;
    stage(&file, &state)?.persist(file)?;
    Ok(())
}
