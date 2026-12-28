//! Device-local Quarto writing projects.
use super::{
    LIBRARY, LIMIT, LOCAL, Outcome, Registry, SOURCE, WRITE, config, digest, keys, replace,
    unchanged,
};
use crate::{papers::MAX_WORKS, styles::writing, table};
use reference_citation::quarto::{self, Format};
use reference_domain::ReferenceId;
use reference_storage::SqliteStore;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

#[cfg(test)]
mod tests;

const NAME: &str = "project-name";
const CHANGED: &str = "project-changed";
const KEY: &str = "project-key";

/// The active destination is independent of the current search and collection.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Catalog {
    /// Local project names in creation order.
    pub(crate) projects: Vec<Project>,
    /// None explicitly keeps the library in clipboard-only mode.
    pub(crate) active: Option<String>,
}

/// First-use order and the exact Quarto aliases previously published.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Project {
    /// Unique display name within the current library.
    pub(crate) name: String,
    /// Canonical absolute file authorized on this device.
    pub(crate) path: PathBuf,
    /// Bibliography dialect, including the distinction between .bib variants.
    pub(crate) format: Format,
    /// Permanent library IDs, one per published record.
    #[serde(with = "ids")]
    pub(crate) ids: Vec<ReferenceId>,
    /// Citation keys aligned with the published IDs.
    pub(crate) keys: Vec<String>,
    digest: String,
}

mod ids {
    use reference_domain::ReferenceId;
    use serde::{Deserialize, Deserializer, Serializer};

    pub(super) fn serialize<S: Serializer>(ids: &[ReferenceId], s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(ids.iter().map(|id| id.0))
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        d: D,
    ) -> Result<Vec<ReferenceId>, D::Error> {
        Ok(Vec::<i64>::deserialize(d)?
            .into_iter()
            .map(ReferenceId)
            .collect())
    }
}

/// Only publish the returned citation after the bibliography is durable.
#[derive(Debug)]
pub(crate) struct Published {
    /// Committed membership and destination.
    pub(crate) catalog: Catalog,
    /// Bracketed citation in selection order.
    pub(crate) text: String,
    /// Newly included works, excluding repeated citations.
    pub(crate) added: usize,
}

/// Read local destinations without granting new export permissions.
pub(crate) fn load(db: &Path) -> Outcome<Catalog> {
    Store::at(&config::config_dir(), db)?.load()
}

/// Create and activate a new dedicated bibliography in an existing folder.
pub(crate) fn create(db: &Path, name: &str, path: &Path, format: Format) -> Outcome<Catalog> {
    Store::at(&config::config_dir(), db)?.create(name, path, format)
}

/// Persist the chosen project or disable automatic additions.
pub(crate) fn select(db: &Path, name: Option<&str>) -> Outcome<Catalog> {
    Store::at(&config::config_dir(), db)?.select(name)
}

/// Commit all selected references to the still-active destination in one operation.
pub(crate) fn publish(db: &Path, target: &str, ids: &[ReferenceId]) -> Outcome<Published> {
    Store::at(&config::config_dir(), db)?.publish(target, ids)
}

/// A recreated file remains reserved by its project even if its bytes match.
pub(super) fn owns(registry: &Registry, path: &Path) -> Outcome<bool> {
    let store = Store {
        registry: registry.clone(),
    };
    Ok(store.load()?.projects.iter().any(|p| p.path == path))
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.trim() == name
        && name.chars().count() <= 100
        && !name.chars().any(char::is_control)
}

fn valid_path(path: &Path, format: Format) -> bool {
    path.is_absolute()
        && path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case(format.extension()))
}

impl Catalog {
    /// Resolve the stored destination without falling back to another project.
    pub(crate) fn active(&self) -> Option<&Project> {
        let name = self.active.as_deref()?;
        self.projects.iter().find(|p| p.name == name)
    }

    fn validate(&self) -> Outcome<()> {
        let mut names = HashSet::new();
        let mut paths = HashSet::new();
        for p in &self.projects {
            if !valid_name(&p.name)
                || !names.insert(p.name.to_lowercase())
                || !valid_path(&p.path, p.format)
                || !paths.insert(&p.path)
                || p.ids.len() > MAX_WORKS
                || p.ids.len() != p.keys.len()
                || p.ids.iter().collect::<HashSet<_>>().len() != p.ids.len()
                || p.keys.iter().any(|key| !quarto::valid_key(key))
            {
                return Err(LOCAL);
            }
        }
        if self.active.is_some() && self.active().is_none() {
            return Err(LOCAL);
        }
        Ok(())
    }
}

// Bind both the canonical library path and its local export instance.
// Backups detach the instance, and a restored library cannot grant writes.
struct Store {
    registry: Registry,
}

impl Store {
    fn at(root: &Path, db: &Path) -> Outcome<Self> {
        Ok(Self {
            registry: Registry::at(root, db)?,
        })
    }

    fn catalog_path(&self) -> Outcome<PathBuf> {
        self.bound_path()?.ok_or(LIBRARY)
    }

    fn bound_path(&self) -> Outcome<Option<PathBuf>> {
        Ok(SqliteStore::optional_export_identity(&self.registry.db)
            .map_err(|_| LIBRARY)?
            .map(|token| self.registry.projects.join(format!("{token}.json"))))
    }

    fn load(&self) -> Outcome<Catalog> {
        if !self.registry.projects.try_exists().map_err(|_| LOCAL)? {
            return Ok(Catalog::default());
        }
        let _lock = self.lock()?;
        match self.bound_path()? {
            Some(path) => self.read(&path),
            None => Ok(Catalog::default()),
        }
    }

    fn read(&self, path: &Path) -> Outcome<Catalog> {
        // The previous writer may have published the bibliography but failed
        // the catalog rename. Recover only the exact bytes, never replay I/O.
        let pending = path.with_extension("pending");
        if let Some(json) = config::legacy_text(&pending, LIMIT).map_err(|_| LOCAL)? {
            let next: Catalog = serde_json::from_str(&json).map_err(|_| LOCAL)?;
            next.validate()?;
            let output = next.active().ok_or(LOCAL)?;
            if unchanged(&output.path, &output.digest).is_ok() {
                fs::rename(pending, path).map_err(|_| LOCAL)?;
                return Ok(next);
            }
            fs::remove_file(pending).map_err(|_| LOCAL)?;
        }
        let Some(json) = config::legacy_text(path, LIMIT).map_err(|_| LOCAL)? else {
            return Ok(Catalog::default());
        };
        let catalog: Catalog = serde_json::from_str(&json).map_err(|_| LOCAL)?;
        catalog.validate()?;
        Ok(catalog)
    }

    fn lock(&self) -> Outcome<fs::File> {
        fs::create_dir_all(&self.registry.projects).map_err(|_| LOCAL)?;
        let lock = fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.registry.projects.join("projects.lock"))
            .map_err(|_| LOCAL)?;
        lock.try_lock().map_err(|_| LOCAL)?;
        Ok(lock)
    }

    fn stage(&self, path: &Path, catalog: &Catalog) -> Outcome<tempfile::NamedTempFile> {
        catalog.validate()?;
        let data = serde_json::to_vec(catalog).map_err(|_| LOCAL)?;
        if data.len() as u64 > LIMIT {
            return Err(LOCAL);
        }
        let mut temp =
            tempfile::NamedTempFile::new_in(&self.registry.projects).map_err(|_| LOCAL)?;
        temp.write_all(&data).map_err(|_| LOCAL)?;
        temp.as_file().sync_all().map_err(|_| LOCAL)?;
        if self.catalog_path()? != path {
            return Err(LIBRARY);
        }
        Ok(temp)
    }

    // Journal updates before publishing. For the first empty file, acquire
    // ownership by exclusive creation first: an unrelated empty file must
    // never authorize subsequent writes after a crash.
    fn commit(
        &self,
        path: &Path,
        catalog: &Catalog,
        write: impl FnOnce() -> Outcome<()>,
    ) -> Outcome<()> {
        let temp = self.stage(path, catalog)?;
        let pending = path.with_extension("pending");
        if catalog.active().ok_or(LOCAL)?.ids.is_empty() {
            write()?;
            temp.persist_noclobber(&pending).map_err(|_| LOCAL)?;
        } else {
            temp.persist_noclobber(&pending).map_err(|_| LOCAL)?;
            if let Err(error) = write() {
                fs::remove_file(&pending).map_err(|_| LOCAL)?;
                return Err(error);
            }
        }
        fs::rename(pending, path).map_err(|_| LOCAL)?;
        Ok(())
    }

    fn create(&self, name: &str, path: &Path, format: Format) -> Outcome<Catalog> {
        let name = name.trim();
        if !valid_name(name) {
            return Err(NAME);
        }
        if !valid_path(path, format) {
            return Err(if format == Format::CslJson {
                "quarto-path"
            } else {
                "quarto-bib-path"
            });
        }
        let parent = path
            .parent()
            .ok_or(WRITE)?
            .canonicalize()
            .map_err(|_| WRITE)?;
        let path = parent.join(path.file_name().ok_or(WRITE)?);
        match path.symlink_metadata() {
            Ok(_) => return Err("quarto-exists"),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(_) => return Err(WRITE),
        }
        if path == self.registry.file || self.registry.list()?.iter().any(|p| p.path == path) {
            return Err("quarto-exists");
        }
        SqliteStore::enable_tracked_exports(&self.registry.db).map_err(|_| LIBRARY)?;
        let _lock = self.lock()?;
        let file = self.catalog_path()?;
        let mut catalog = self.read(&file)?;
        if catalog
            .projects
            .iter()
            .any(|p| p.name.to_lowercase() == name.to_lowercase())
        {
            return Err(NAME);
        }
        if path == file || catalog.projects.iter().any(|p| p.path == path) {
            return Err("quarto-exists");
        }
        let data: &[u8] = if format == Format::CslJson {
            b"[]\n"
        } else {
            b""
        };
        catalog.projects.push(Project {
            name: name.into(),
            path: path.clone(),
            format,
            ids: vec![],
            keys: vec![],
            digest: digest(data),
        });
        catalog.active = Some(name.into());
        self.commit(&file, &catalog, || {
            let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|_| WRITE)?;
            temp.write_all(data).map_err(|_| WRITE)?;
            temp.as_file().sync_all().map_err(|_| WRITE)?;
            temp.persist_noclobber(&path).map_err(|e| {
                if e.error.kind() == io::ErrorKind::AlreadyExists {
                    "quarto-exists"
                } else {
                    WRITE
                }
            })?;
            Ok(())
        })?;
        Ok(catalog)
    }

    fn select(&self, name: Option<&str>) -> Outcome<Catalog> {
        if name.is_none() && !self.registry.projects.try_exists().map_err(|_| LOCAL)? {
            return Ok(Catalog::default());
        }
        let _lock = self.lock()?;
        let Some(file) = self.bound_path()? else {
            return if name.is_none() {
                Ok(Catalog::default())
            } else {
                Err(LIBRARY)
            };
        };
        let mut catalog = self.read(&file)?;
        if name.is_some_and(|name| !catalog.projects.iter().any(|p| p.name == name)) {
            return Err(CHANGED);
        }
        catalog.active = name.map(str::to_owned);
        self.stage(&file, &catalog)?
            .persist(&file)
            .map_err(|_| LOCAL)?;
        Ok(catalog)
    }

    fn publish(&self, target: &str, ids: &[ReferenceId]) -> Outcome<Published> {
        if ids.is_empty() {
            return Err(SOURCE);
        }
        let file = self.catalog_path()?;
        let _lock = self.lock()?;
        let mut catalog = self.read(&file)?;
        if catalog.active.as_deref() != Some(target) {
            return Err(CHANGED);
        }
        let p = catalog
            .projects
            .iter_mut()
            .find(|p| p.name == target)
            .ok_or(CHANGED)?;
        if self.registry.list()?.iter().any(|link| link.path == p.path) {
            return Err(LOCAL);
        }
        unchanged(&p.path, &p.digest)?;
        let previous = p.ids.len();
        let mut members = p.ids.iter().copied().collect::<HashSet<_>>();
        p.ids
            .extend(ids.iter().copied().filter(|id| members.insert(*id)));
        if p.ids.len() > MAX_WORKS {
            return Err("project-limit");
        }
        let works = SqliteStore::read_selection(&self.registry.db, &p.ids).map_err(|_| SOURCE)?;
        let offered = keys(&works);
        if !offered.starts_with(&p.keys) {
            return Err(KEY);
        }
        let export = quarto::prepare_as(&works, p.format).map_err(|_| SOURCE)?;
        if !export.errors().is_empty() {
            return Err(KEY);
        }
        let index: HashMap<_, _> = p.ids.iter().zip(&offered).collect();
        let mut seen = HashSet::new();
        let selected = ids
            .iter()
            .filter(|id| seen.insert(*id))
            .map(|id| index.get(id).copied().cloned().ok_or(SOURCE))
            .collect::<Outcome<Vec<_>>>()?;
        let added = p.ids.len() - previous;
        let data = export.content().as_bytes();
        let hash = digest(data);
        if self.catalog_path()? != file {
            return Err(LIBRARY);
        }
        if !writing::unchanged(&self.registry.db, &works) {
            return Err(SOURCE);
        }
        if hash != p.digest {
            let expected = std::mem::replace(&mut p.digest, hash);
            p.keys = offered;
            let output = p.path.clone();
            self.commit(&file, &catalog, || {
                replace(&output, &expected, |temp| temp.write_all(data))
            })?;
        } else {
            unchanged(&p.path, &hash)?;
        }
        Ok(Published {
            catalog,
            text: table::citation(&selected),
            added,
        })
    }
}
