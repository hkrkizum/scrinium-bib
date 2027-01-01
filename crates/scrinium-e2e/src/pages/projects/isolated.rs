//! A new library, manuscript folder and writing-project registry per scenario.
use super::path_text;
use crate::{driver::Desktop, environment::Result, pages::Work};
use serde_json::Value;
use std::{fs, path::PathBuf};

pub(super) struct Project {
    pub folder: PathBuf,
    pub db: PathBuf,
    config: PathBuf,
}

impl Project {
    /// Reserve a fresh subdirectory of the current desktop worker.
    pub fn new(d: &Desktop, name: &str) -> Result<Self> {
        let folder = d.home().join(name);
        fs::create_dir(&folder)?;
        Ok(Self {
            db: folder.join("library.sqlite3"),
            config: folder.join("settings"),
            folder,
        })
    }

    /// Register one work through the form in a newly created library.
    pub fn create(&self, d: &Desktop, work: Work) -> Result<String> {
        d.create_at(
            &self.db,
            &[("SCRINIUM_CONFIG_DIR", path_text(&self.config)?)],
            |d| work.register_at(d, &self.db),
        )
    }

    /// Launch another session with the same library and settings.
    pub fn reopen(&self, d: &Desktop, run: impl FnOnce(&Desktop) -> Result) -> Result {
        d.start_with_env(
            Some(&self.db),
            &[("SCRINIUM_CONFIG_DIR", path_text(&self.config)?)],
            run,
        )
    }

    /// Find a single JSON project registry once publication has completed.
    pub fn registry(&self) -> Result<Option<PathBuf>> {
        let root = self.config.join("projects");
        if !root.try_exists()? {
            return Ok(None);
        }
        let mut file = None;
        for folder in fs::read_dir(root)? {
            let folder = folder?;
            if !folder.file_type()?.is_dir() {
                continue;
            }
            for entry in fs::read_dir(folder.path())? {
                let path = entry?.path();
                if path.extension().is_some_and(|ext| ext == "json") && file.replace(path).is_some()
                {
                    return Err("More than one project registry in isolated profile".into());
                }
            }
        }
        Ok(file)
    }

    /// Read the current catalog, returning null until it exists.
    pub fn catalog(&self) -> Result<Value> {
        match self.registry()? {
            Some(path) => Ok(serde_json::from_slice(&fs::read(path)?)?),
            None => Ok(Value::Null),
        }
    }
}
