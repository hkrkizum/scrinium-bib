//! Device-local Quarto and manuscript projects.
use super::destination::{
    LIBRARY, LIMIT, LOCAL, Outcome, Registry, SOURCE, WRITE, digest, file_digest, keys, replace,
    unchanged,
};
use crate::{config, policy::MAX_WORKS, services::snapshot};
use reference_citation::quarto::{self, Format};
use reference_domain::ReferenceId;
use reference_storage::SqliteStore;
use reference_word_docx::draft::Syntax;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

mod filter;
mod lifecycle;
mod manage;
pub mod references;
mod repair;
pub use self::repair::{Repairs, fingerprint};
mod seed;
mod word;
pub use self::lifecycle::Stage;
pub use self::manage::{Change, Review, Setting, after_edit, apply, configure, preview};
pub use self::seed::{Seed, adopt, inspect};
pub use self::word::{ProjectFormat, create_manuscript_with, set_syntax};
#[cfg(test)]
mod tests;

const NAME: &str = "project-name";
const CHANGED: &str = "project-changed";
const KEY: &str = "project-key";

/// The active destination is independent of the current search and collection.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    /// Local project names in creation order.
    pub projects: Vec<Project>,
    /// None explicitly keeps the library in clipboard-only mode.
    pub active: Option<String>,
    // Only the destination involved in an interrupted update waits for
    // reconnection. Other projects continue to use the committed catalog.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    deferred: Vec<Project>,
}

/// First-use order and the exact Quarto aliases previously published.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    /// Unique display name within the current library.
    pub name: String,
    /// Canonical absolute file authorized on this device.
    pub path: PathBuf,
    /// Read-only manuscript or writable bibliography dialect.
    pub format: ProjectFormat,
    /// Marker grammar for this project. Quarto always uses Pandoc.
    pub syntax: Syntax,
    /// Office library identity bound when a manuscript was registered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub word_identity: Option<String>,
    /// Permanent library IDs, one per published record.
    #[serde(with = "ids")]
    pub ids: Vec<ReferenceId>,
    /// Citation keys aligned with the published IDs.
    pub keys: Vec<String>,
    /// Approved local differences between published and native citation keys.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub bindings: std::collections::BTreeMap<String, String>,
    /// Overrides for future copies only. An empty value suppresses the hint.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub labels: std::collections::BTreeMap<String, String>,
    /// Refresh public metadata on a successful library edit.
    #[serde(default)]
    pub auto: bool,
    /// Use readable citation labels with the sibling Quarto filter.
    #[serde(default)]
    pub labeled: bool,
    /// Current workflow phase. Legacy projects start in writing mode.
    #[serde(default)]
    pub stage: Stage,
    /// The author-owned prefix of a previously existing file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<Seed>,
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
pub struct Published {
    /// Committed membership and destination.
    pub catalog: Catalog,
    /// Bracketed citation in selection order.
    pub text: String,
    /// Newly included works, excluding repeated citations.
    pub added: usize,
}

/// Read local destinations without granting new export permissions.
pub fn load(db: &Path) -> Outcome<Catalog> {
    Store::at(&config::config_dir(), db)?.load()
}

/// A pending output must be recovered by a writer, never by the watch loop.
pub const BUSY: &str = "project-publishing";

/// Poll only the committed catalog path. Recovery belongs to an explicit writer.
pub fn published_file(db: &Path) -> Outcome<PathBuf> {
    Store::at(&config::config_dir(), db)?
        .published_file()?
        .ok_or(LIBRARY)
}

/// Read only the last atomic commit, without creating lock files or recovering outputs.
pub fn published(db: &Path) -> Outcome<Catalog> {
    Store::at(&config::config_dir(), db)?.published()
}

/// Create and activate a new dedicated bibliography in an existing folder.
pub fn create(db: &Path, name: &str, path: &Path, format: Format) -> Outcome<Catalog> {
    Store::at(&config::config_dir(), db)?.create(name, path, format)
}

/// Persist the chosen project or disable automatic additions.
pub fn select(db: &Path, name: Option<&str>) -> Outcome<Catalog> {
    Store::at(&config::config_dir(), db)?.select(name)
}

/// Commit all selected references to the still-active destination in one operation.
pub fn publish(db: &Path, target: &str, ids: &[ReferenceId]) -> Outcome<Published> {
    Store::at(&config::config_dir(), db)?.publish(target, ids)
}

/// Validate a page-decorated citation before committing any membership change.
pub fn publish_with(
    db: &Path,
    target: &str,
    ids: &[ReferenceId],
    locator: Option<&str>,
) -> Outcome<Published> {
    Store::at(&config::config_dir(), db)?.publish_with(target, ids, locator)
}

/// A recreated file remains reserved by its project even if its bytes match.
pub(super) fn owns(registry: &Registry, path: &Path) -> Outcome<bool> {
    let store = Store {
        registry: registry.clone(),
    };
    Ok(store.load()?.reserved(path))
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
    pub fn active(&self) -> Option<&Project> {
        let name = self.active.as_deref()?;
        self.projects.iter().find(|p| p.name == name)
    }

    /// True when reconciliation requires reconnecting a destination.
    pub fn waiting(&self, name: &str) -> bool {
        self.deferred.iter().any(|output| output.name == name)
    }

    fn reserved(&self, path: &Path) -> bool {
        self.projects
            .iter()
            .chain(&self.deferred)
            .any(|p| p.path == path)
    }

    fn validate(&self) -> Outcome<()> {
        if !self.deferred.is_empty() {
            // Validate staged entries under the same rules and do not allow
            // changes of ownership while their destination is unavailable.
            let mut restored = self.clone();
            for held in std::mem::take(&mut restored.deferred) {
                if held.is_manuscript() {
                    return Err(LOCAL);
                }
                if let Some(p) = restored.projects.iter_mut().find(|p| p.name == held.name) {
                    if p.path != held.path
                        || p.format != held.format
                        || p.digest == held.digest
                        || p.stage != held.stage
                        || p.auto != held.auto
                        || p.labeled != held.labeled
                    {
                        return Err(LOCAL);
                    }
                    *p = held;
                } else if held.ids.is_empty() && held.seed.is_none() {
                    restored.projects.push(held);
                } else {
                    return Err(LOCAL);
                }
            }
            restored.validate()?;
        }
        let mut names = HashSet::new();
        let mut paths = HashSet::new();
        for p in &self.projects {
            if !valid_name(&p.name)
                || !names.insert(p.name.to_lowercase())
                || !p.valid_target()
                || !paths.insert(&p.path)
                || (p.auto && p.stage != Stage::Writing)
                || (p.labeled && p.is_manuscript())
                || p.count() > MAX_WORKS
                || p.ids.len() != p.keys.len()
                || !p.consistent()
                || !p.valid_keys()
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

    fn published_file(&self) -> Outcome<Option<PathBuf>> {
        let Some(file) = self.bound_path()? else {
            return Ok(None);
        };
        if file
            .with_extension("pending")
            .try_exists()
            .map_err(|_| LOCAL)?
        {
            Err(BUSY)
        } else {
            Ok(Some(file))
        }
    }

    fn published(&self) -> Outcome<Catalog> {
        self.committed_snapshot()?.ok_or(LIBRARY)
    }

    fn committed_snapshot(&self) -> Outcome<Option<Catalog>> {
        let Some(file) = self.published_file()? else {
            return Ok(None);
        };
        let catalog = Self::committed(&file)?;
        if self.published_file()?.as_ref() != Some(&file) {
            return Err(LIBRARY);
        }
        Ok(Some(catalog))
    }

    fn committed(path: &Path) -> Outcome<Catalog> {
        let catalog: Catalog = match config::legacy_text(path, LIMIT).map_err(|_| LOCAL)? {
            Some(json) => serde_json::from_str(&json).map_err(|_| LOCAL)?,
            None => Catalog::default(),
        };
        catalog.validate()?;
        Ok(catalog)
    }

    fn read(&self, path: &Path) -> Outcome<Catalog> {
        // The previous writer may have published the bibliography but failed
        // the catalog rename. Recover only the exact bytes, never replay I/O.
        let mut previous = Self::committed(path)?;
        let pending = path.with_extension("pending");
        if let Some(json) = config::legacy_text(&pending, LIMIT).map_err(|_| LOCAL)? {
            let next: Catalog = serde_json::from_str(&json).map_err(|_| LOCAL)?;
            next.validate()?;
            // An inactive project can also be updated. Recover only the
            // single changed file, never the unrelated active destination.
            let mut changed = next
                .projects
                .iter()
                .filter(|p| !previous.projects.contains(p));
            let output = changed.next().ok_or(LOCAL)?;
            if output.is_manuscript() || changed.next().is_some() {
                return Err(LOCAL);
            }
            if !previous.deferred.contains(output) {
                if previous.waiting(&output.name) {
                    return Err(LOCAL);
                }
                previous.deferred.push(output.clone());
                // Persist the suspended revision first. If cleanup fails,
                // an identical journal is recognized on the next load.
                self.stage(path, &previous)?
                    .persist(path)
                    .map_err(|_| LOCAL)?;
            }
            fs::remove_file(pending).map_err(|_| LOCAL)?;
        }
        let mut changed = false;
        for output in std::mem::take(&mut previous.deferred) {
            let Ok(actual) = file_digest(&output.path) else {
                previous.deferred.push(output);
                continue;
            };
            if actual == output.digest {
                if let Some(project) = previous.projects.iter_mut().find(|p| p.name == output.name)
                {
                    *project = output;
                } else {
                    // Recovery of a new output must not switch away from a
                    // different active project selected since the interruption.
                    previous.projects.push(output);
                }
            }
            changed = true;
        }
        if changed {
            self.stage(path, &previous)?
                .persist(path)
                .map_err(|_| LOCAL)?;
        }
        Ok(previous)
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
        self.persist_output(
            path,
            catalog,
            catalog.active().ok_or(LOCAL)?.ids.is_empty(),
            write,
        )
    }

    fn persist_output(
        &self,
        path: &Path,
        catalog: &Catalog,
        creating: bool,
        write: impl FnOnce() -> Outcome<()>,
    ) -> Outcome<()> {
        let temp = self.stage(path, catalog)?;
        let pending = path.with_extension("pending");
        if creating {
            write()?;
            temp.persist_noclobber(&pending).map_err(|_| LOCAL)?;
        } else {
            temp.persist_noclobber(&pending).map_err(|_| LOCAL)?;
            if let Err(error) = write() {
                fs::remove_file(&pending).map_err(|_| LOCAL)?;
                return Err(error);
            }
        }
        #[cfg(test)]
        crate::interruption::stop_at("output");
        fs::rename(pending, path).map_err(|_| LOCAL)?;
        Ok(())
    }

    fn create(&self, name: &str, path: &Path, format: Format) -> Outcome<Catalog> {
        self.enroll(
            name,
            path,
            ProjectFormat::Quarto(format),
            None,
            Syntax::Pandoc,
        )
    }

    fn enroll(
        &self,
        name: &str,
        path: &Path,
        format: ProjectFormat,
        seed: Option<Seed>,
        syntax: Syntax,
    ) -> Outcome<Catalog> {
        let name = name.trim();
        if !valid_name(name) {
            return Err(NAME);
        }
        if !format.accepts(&syntax) {
            return Err(word::SYNTAX);
        }
        if let ProjectFormat::Quarto(dialect) = format
            && !valid_path(path, dialect)
        {
            return Err(if dialect == Format::CslJson {
                "quarto-path"
            } else {
                "quarto-bib-path"
            });
        }
        if format.is_manuscript() && !path.is_absolute() {
            return Err(word::MANUSCRIPT);
        }
        let parent = path
            .parent()
            .ok_or(WRITE)?
            .canonicalize()
            .map_err(|_| WRITE)?;
        let path = parent.join(path.file_name().ok_or(WRITE)?);
        if format.is_manuscript() {
            if !word::regular_manuscript(&path, format) || seed.is_some() {
                return Err(word::MANUSCRIPT);
            }
        } else if seed.is_none() {
            match path.symlink_metadata() {
                Ok(_) => return Err("quarto-exists"),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(_) => return Err(WRITE),
            }
        }
        // Acquire the same locks in the same order as Registry::track.
        let _exports = self.registry.lock()?;
        self.check_output_path(&path)?;
        if self.registry.recover()?.iter().any(|p| p.path == path) {
            return Err("quarto-exists");
        }
        SqliteStore::enable_tracked_exports(&self.registry.db).map_err(|_| LIBRARY)?;
        let _lock = self.lock()?;
        let file = self.catalog_path()?;
        let mut catalog = self.read(&file)?;
        if catalog
            .projects
            .iter()
            .chain(&catalog.deferred)
            .any(|p| p.name.to_lowercase() == name.to_lowercase())
        {
            return Err(NAME);
        }
        if path == file || catalog.reserved(&path) {
            return Err("quarto-exists");
        }
        let data: &[u8] = if format == ProjectFormat::Quarto(Format::CslJson) {
            b"[]\n"
        } else {
            b""
        };
        catalog.projects.push(Project {
            name: name.into(),
            path: path.clone(),
            format,
            syntax,
            word_identity: if format.is_manuscript() {
                Some(SqliteStore::bind_word(&self.registry.db).map_err(|_| LIBRARY)?)
            } else {
                None
            },
            ids: vec![],
            keys: vec![],
            bindings: Default::default(),
            labels: Default::default(),
            auto: false,
            labeled: false,
            stage: Stage::Writing,
            digest: seed
                .as_ref()
                .map_or_else(|| digest(data), |s| s.digest.clone()),
            seed,
        });
        catalog.active = Some(name.into());
        if let Some(project) = catalog
            .active()
            .filter(|p| p.is_manuscript() || p.seed.is_some())
        {
            let staged = self.stage(&file, &catalog)?;
            project.verify_output()?;
            staged.persist(&file).map_err(|_| LOCAL)?;
            return Ok(catalog);
        }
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
        self.publish_with(target, ids, None)
    }

    fn publish_with(
        &self,
        target: &str,
        ids: &[ReferenceId],
        locator: Option<&str>,
    ) -> Outcome<Published> {
        if ids.is_empty() {
            return Err(SOURCE);
        }
        let file = self.catalog_path()?;
        let _lock = self.lock()?;
        let mut catalog = self.read(&file)?;
        if catalog.active.as_deref() != Some(target) {
            return Err(CHANGED);
        }
        let before = catalog.active().ok_or(CHANGED)?;
        if before.is_manuscript()
            && ids.iter().collect::<HashSet<_>>().len() > reference_word_docx::draft::MAX_GROUP
        {
            return Err("project-word-group-limit");
        }
        if let Some(revision) = before.confirmed_revision(&file, ids)? {
            let text = before.copy_text(&self.registry.db, ids, locator)?;
            if before.stamp(&self.registry.db)? == revision {
                if self.catalog_path()? != file {
                    return Err(LIBRARY);
                }
                // A read-only copy has no staged write. Validate ownership and
                // hash the destination once, after confirming the library stamp.
                self.check_inputs(before)?;
                return Ok(Published {
                    catalog,
                    text,
                    added: 0,
                });
            }
        }
        let (next, data, revision) = self.prepare(before, &Change::Add(ids.to_owned()))?;
        let added = next.ids.len() - before.ids.len();
        let text = next.copy_text(&self.registry.db, ids, locator)?;
        let key = revision.and_then(|stamp| next.receipt(&file).ok().map(|seal| (seal, stamp)));
        self.write_output(&file, &mut catalog, next, &data, None)?;
        LAST_PUBLICATION.with(|last| *last.borrow_mut() = key);
        Ok(Published {
            catalog,
            text,
            added,
        })
    }
}

// A database worker publishes in order. Retain just two digests for its last
// successful bibliography. This optimization never authorizes a write.
type Receipt = (String, [u8; 32]);
thread_local! {
    static LAST_PUBLICATION:std::cell::RefCell<Option<Receipt>>=const{std::cell::RefCell::new(None)};
}

impl Project {
    fn receipt(&self, catalog: &Path) -> Outcome<String> {
        // The catalog path binds both this library and its export identity.
        // Project serialization covers target, aliases, keys, seed and file digest.
        Ok(digest(
            &serde_json::to_vec(&(catalog, self)).map_err(|_| LOCAL)?,
        ))
    }

    fn stamp(&self, db: &Path) -> Outcome<[u8; 32]> {
        SqliteStore::reader(db)
            .and_then(|reader| reader.selection_stamp(&self.ids))
            .map_err(|_| SOURCE)
    }

    fn confirmed_revision(&self, file: &Path, ids: &[ReferenceId]) -> Outcome<Option<[u8; 32]>> {
        if self.is_manuscript() || self.stage != Stage::Writing || self.ids.is_empty() {
            return Ok(None);
        }
        let members = self.ids.iter().collect::<HashSet<_>>();
        if !ids.iter().all(|id| members.contains(id)) {
            return Ok(None);
        }
        let seal = self.receipt(file)?;
        Ok(LAST_PUBLICATION.with(|last| {
            last.borrow()
                .as_ref()
                .filter(|(id, _)| id == &seal)
                .map(|(_, stamp)| *stamp)
        }))
    }

    fn copy_text(&self, db: &Path, ids: &[ReferenceId], locator: Option<&str>) -> Outcome<String> {
        let mut index = HashMap::new();
        for (id, key) in self.ids.iter().zip(&self.keys) {
            if !index.contains_key(id) || !self.bindings.contains_key(key) {
                index.insert(id, key);
            }
        }
        let mut seen = HashSet::new();
        let selected = ids
            .iter()
            .filter(|id| seen.insert(*id))
            .map(|id| index.get(id).copied().cloned().ok_or(SOURCE))
            .collect::<Outcome<Vec<_>>>()?;
        self.citation_for(db, &selected, locator)
    }
}
