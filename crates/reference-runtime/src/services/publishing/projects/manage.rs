//! A review is valid for one project revision and one exact output.
use super::super::destination::EXTERNAL;
use super::*;
use crate::{
    config::changes::Batch,
    contracts::{PublicationChange, Update},
};
use reference_storage::LibraryFile;

/// Requested membership change in the displayed project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// Keep first publication order and ignore repeats.
    Add(Vec<ReferenceId>),
    /// This affects only the bibliography, not the library.
    Remove(ReferenceId),
    /// One displayed key may have other aliases for the same work.
    RemoveKey(String),
    /// Apply all approved repairs as a single reviewed revision.
    Repair(Repairs),
    /// Rebuild from current library metadata.
    Refresh,
}

/// Consent to update a particular local output.
#[derive(Debug, Clone)]
pub enum Setting {
    /// Enable or pause updates on saved edits.
    Auto(bool),
    /// Install and use the Quarto filter for readable citation labels.
    Labeled(bool),
    /// Override the display hint for a registered work or reset to the library label.
    Label(String, Option<String>),
    /// Change the publication policy for this project.
    Stage(Stage),
    /// Point the project to an explicitly confirmed copy of its last output.
    Relocate(PathBuf),
}

/// The catalog path includes both the canonical library path and the local
/// export identity. Also check the physical file, even after a byte-for-byte
/// replacement at the same path.
#[derive(Debug, Clone, Eq, PartialEq)]
struct Owner {
    catalog: PathBuf,
    library: LibraryFile,
}

/// Immutable preview with bounded changed-line excerpts. The caller cannot
/// transplant the approval to another project with identical output.
///
/// ```compile_fail,E0616
/// use reference_runtime::services::publishing::projects::{Project, Review};
/// fn retarget(review: &mut Review, other: Project) {
///     review.before = other;
/// }
/// ```
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Review {
    owner: Owner,
    before: Project,
    keys: Vec<String>,
    old_text: String,
    new_text: String,
    pub(super) change: Change,
    pub(super) proof: Option<repair::Proof>,
    revision: Option<[u8; 32]>,
    digest: String,
}

impl Review {
    /// Exact original catalog entry.
    pub fn before(&self) -> &Project {
        &self.before
    }

    /// Published keys in the proposed order.
    pub fn keys(&self) -> &[String] {
        &self.keys
    }

    /// Previous and proposed text excerpts.
    pub fn excerpts(&self) -> (&str, &str) {
        (&self.old_text, &self.new_text)
    }

    /// Added keys in publication order and removed keys in original order.
    pub fn key_changes(&self) -> (Vec<&str>, Vec<&str>) {
        let original = self.before.published_keys().collect::<HashSet<_>>();
        let proposed = self.keys.iter().collect::<HashSet<_>>();
        let added = self
            .keys
            .iter()
            .filter(|key| !original.contains(*key))
            .map(String::as_str)
            .collect();
        let removed = self
            .before
            .published_keys()
            .filter(|key| !proposed.contains(*key))
            .map(String::as_str)
            .collect();
        (added, removed)
    }

    /// Whether applying this preview would replace the file.
    pub fn changed(&self) -> bool {
        self.before.digest != self.digest || self.proof.is_some()
    }
}

/// Compute a preview without writing the bibliography.
pub fn preview(db: &Path, project: &Project, change: Change) -> Outcome<Review> {
    Store::at(&config::config_dir(), db)?.preview(project, change)
}

/// Revalidate a previously previewed update before replacing any bytes.
pub fn apply(db: &Path, review: &Review) -> Outcome<Catalog> {
    Store::at(&config::config_dir(), db)?.apply(review)
}

/// Update one device's project preferences.
pub fn configure(db: &Path, project: &Project, setting: Setting) -> Outcome<Catalog> {
    Store::at(&config::config_dir(), db)?.configure(project, setting)
}

/// Update each explicitly opted-in project independently.
pub fn after_edit(db: &Path, id: ReferenceId) -> Outcome<(Catalog, Vec<String>)> {
    Store::at(&config::config_dir(), db)?.after_edit(id)
}

fn excerpts(old: &str, new: &str) -> (String, String) {
    let offset = old
        .lines()
        .zip(new.lines())
        .take_while(|(a, b)| a == b)
        .count();
    let excerpt = |text: &str| {
        text.lines()
            .skip(offset)
            .take(4)
            .flat_map(|line| line.chars().chain(['\n']))
            .take(480)
            .collect()
    };
    (excerpt(old), excerpt(new))
}

impl Registry {
    /// Check each affected project once, even when several members changed.
    pub(crate) fn refresh_projects(
        &self,
        batch: &Batch,
    ) -> Outcome<Vec<Update<Project, &'static str>>> {
        if !batch.all && batch.papers.is_empty() {
            return Ok(Vec::new());
        }
        let store = Store {
            registry: self.clone(),
        };
        // Startup enumeration must not take the writer lock away from a copy.
        // Recovery, preview and apply still lock and recheck the live catalog.
        if !self.projects.try_exists().map_err(|_| LOCAL)? {
            return Ok(Vec::new());
        }
        let mut catalog = match store.committed_snapshot() {
            Ok(None) => return Ok(Vec::new()),
            Ok(Some(catalog)) if catalog.deferred.is_empty() => catalog,
            Ok(Some(_)) | Err(BUSY) => store.load()?,
            Err(error) => return Err(error),
        };
        let mut checked = Vec::new();
        for project in std::mem::take(&mut catalog.projects) {
            if project.is_manuscript()
                || project.stage == Stage::Archived
                || project.ids.is_empty()
                || (!batch.all && !project.ids.iter().any(|id| batch.papers.contains(id)))
            {
                continue;
            }
            let result = if catalog.waiting(&project.name) {
                Err("repair36-waiting")
            } else {
                store.refresh(&project)
            };
            checked.push(Update {
                target: project,
                result,
            });
        }
        Ok(checked)
    }
}

impl Store {
    fn owner(&self) -> Outcome<Owner> {
        Ok(Owner {
            library: LibraryFile::capture(&self.registry.db).map_err(|_| LIBRARY)?,
            catalog: self.catalog_path()?,
        })
    }

    fn refresh(&self, project: &Project) -> Outcome<PublicationChange> {
        let review = self.preview(project, Change::Refresh)?;
        if !review.changed() {
            return Ok(PublicationChange::Unchanged);
        }
        if !project.auto {
            return Ok(PublicationChange::NeedsReview);
        }
        // Recheck the exact revision, including consent and the external file.
        self.apply(&review)?;
        Ok(PublicationChange::Updated)
    }

    pub(super) fn after_edit(&self, id: ReferenceId) -> Outcome<(Catalog, Vec<String>)> {
        let batch = Batch {
            papers: [id].into(),
            ..Batch::default()
        };
        let pending = self
            .registry
            .refresh_projects(&batch)?
            .into_iter()
            .filter(Update::needs_attention)
            .map(|row| row.target.name)
            .collect();
        Ok((self.load()?, pending))
    }

    pub(super) fn preview(&self, before: &Project, change: Change) -> Outcome<Review> {
        let _lock = self.lock()?;
        let owner = self.owner()?;
        if !self.read(&owner.catalog)?.projects.contains(before) {
            return Err(CHANGED);
        }
        let (next, data, revision) = self.prepare(before, &change)?;
        let old = if before.is_manuscript() {
            before.word_entries()?
        } else {
            fs::read_to_string(&before.path).map_err(|_| EXTERNAL)?
        };
        if digest(old.as_bytes()) != before.digest {
            return Err(EXTERNAL);
        }
        let (old_text, new_text) = excerpts(&old, &data);
        Ok(Review {
            owner,
            revision,
            before: before.clone(),
            keys: next.all_keys(),
            proof: next.proof(&self.registry.db, &change)?,
            change,
            old_text,
            new_text,
            digest: next.digest,
        })
    }

    pub(super) fn apply(&self, review: &Review) -> Outcome<Catalog> {
        let _lock = self.lock()?;
        if self.owner()? != review.owner {
            return Err(CHANGED);
        }
        let file = &review.owner.catalog;
        let mut catalog = self.read(file)?;
        if !catalog.projects.contains(&review.before) {
            return Err(CHANGED);
        }
        let (next, data, revision) = self.prepare(&review.before, &review.change)?;
        if revision != review.revision
            || next.proof(&self.registry.db, &review.change)? != review.proof
        {
            return Err(CHANGED);
        }
        self.write_output(file, &mut catalog, next, &data, Some(review))?;
        Ok(catalog)
    }

    pub(super) fn check_inputs(&self, before: &Project) -> Outcome<()> {
        if self
            .registry
            .list()?
            .iter()
            .any(|link| link.path == before.path)
        {
            return Err(LOCAL);
        }
        self.check_output_path(&before.path)?;
        before.verify_identity(&self.registry.db)?;
        before.verify_output()
    }

    pub(super) fn prepare(
        &self,
        before: &Project,
        change: &Change,
    ) -> Outcome<(Project, String, Option<[u8; 32]>)> {
        self.check_inputs(before)?;
        let mut revision = None;
        let mut next = before.clone();
        match change {
            Change::Add(ids) => {
                if ids.is_empty() {
                    return Err(SOURCE);
                }
                let mut members = next.ids.iter().copied().collect::<HashSet<_>>();
                next.ids
                    .extend(ids.iter().copied().filter(|id| members.insert(*id)));
            }
            Change::Remove(_) | Change::RemoveKey(_) => {
                let pos = match change {
                    Change::Remove(id) => next.ids.iter().position(|item| item == id),
                    Change::RemoveKey(key) => next.keys.iter().position(|item| item == key),
                    _ => None,
                }
                .ok_or(SOURCE)?;
                next.ids.remove(pos);
                let key = next.keys.remove(pos);
                next.bindings.remove(&key);
                next.labels.remove(&key);
            }
            Change::Repair(plan) => plan.revise(&self.registry.db, &mut next)?,
            Change::Refresh if next.is_manuscript() => return Err(word::MANUSCRIPT),
            Change::Refresh => {}
        }
        if next.count() > MAX_WORKS {
            return Err("project-limit");
        }
        // Only newly requested items need metadata. Unrelated, deleted
        // references must not prevent removing stale Word bindings.
        let data = if next.is_manuscript() {
            if let Change::Add(ids) = change {
                let mut keys = before.word_keys(&self.registry.db, ids)?;
                for id in &next.ids[before.ids.len()..] {
                    next.keys.push(keys.remove(id).ok_or(SOURCE)?);
                }
                if !next.valid_keys() {
                    return Err(KEY);
                }
            }
            next.word_entries()?
        } else if next.ids.is_empty() {
            if next.format == ProjectFormat::Quarto(Format::CslJson) {
                "[]\n".into()
            } else {
                String::new()
            }
        } else {
            let (works, stamp) = SqliteStore::reader(&self.registry.db)
                .and_then(|db| db.versioned_selection(&next.ids))
                .map_err(|_| SOURCE)?;
            let offered = keys(&works);
            if !offered
                .iter()
                .map(String::as_str)
                .zip(&next.keys)
                .all(|(native, key)| native == next.source_key(key))
            {
                return Err(KEY);
            }
            next.keys.extend(offered.into_iter().skip(next.keys.len()));
            if !next.valid_keys() || !next.consistent() {
                return Err(KEY);
            }
            let export = next.export(&works)?;
            if next.stamp(&self.registry.db)? != stamp {
                return Err(SOURCE);
            }
            revision = Some(stamp);
            export.content().to_owned()
        };
        let data = before.compose(data)?;
        next.digest = digest(data.as_bytes());
        Ok((next, data, revision))
    }

    pub(super) fn write_output(
        &self,
        file: &Path,
        catalog: &mut Catalog,
        next: Project,
        data: &str,
        approval: Option<&Review>,
    ) -> Outcome<()> {
        if self.catalog_path()? != file {
            return Err(LIBRARY);
        }
        let p = catalog
            .projects
            .iter_mut()
            .find(|p| p.name == next.name)
            .ok_or(CHANGED)?;
        if p.format != next.format || p.path != next.path {
            return Err(CHANGED);
        }
        if let Some(review) = approval
            && (*p != review.before
                || next.digest != review.digest
                || !next.published_keys().eq(&review.keys)
                || LibraryFile::capture(&self.registry.db).map_err(|_| LIBRARY)?
                    != review.owner.library)
        {
            return Err(CHANGED);
        }
        if next.is_manuscript() {
            next.verify_identity(&self.registry.db)?;
            next.verify_output()?;
            if *p != next {
                *p = next;
                self.stage(file, catalog)?
                    .persist(file)
                    .map_err(|_| LOCAL)?;
            }
            return Ok(());
        }
        if next.digest == p.digest {
            unchanged(&p.path, &p.digest)?;
            if *p != next {
                next.stage.permit_change(approval.is_some())?;
                *p = next;
                self.stage(file, catalog)?
                    .persist(file)
                    .map_err(|_| LOCAL)?;
            }
            return Ok(());
        }
        p.stage.permit_change(approval.is_some())?;
        let output = p.path.clone();
        let expected = p.digest.clone();
        *p = next;
        self.persist_output(file, catalog, false, || {
            replace(&output, &expected, |temp| temp.write_all(data.as_bytes()))
        })
    }
}

#[cfg(test)]
thread_local! {
    static FORMATS:std::cell::Cell<usize>=const{std::cell::Cell::new(0)};
}

#[cfg(test)]
pub(super) fn formats() -> usize {
    FORMATS.with(std::cell::Cell::get)
}

impl Project {
    fn export(&self, works: &[reference_domain::Reference]) -> Outcome<quarto::Export> {
        if works.len() != self.keys.len() {
            return Err(KEY);
        }
        #[cfg(test)]
        FORMATS.with(|n| n.set(n.get() + 1));
        let mut published = works.to_vec();
        for (work, key) in published.iter_mut().zip(&self.keys) {
            // A manually approved key must not be aliased again during publication.
            if work.citation_key.publication() != self.source_key(key) {
                return Err(KEY);
            }
            work.citation_key = reference_domain::CitationKey::new(key).ok_or(KEY)?;
        }
        let export = quarto::prepare_published(&published, self.format.bibliography()?)
            .map_err(|_| SOURCE)?;
        if !export.errors().is_empty() {
            return Err(KEY);
        }
        Ok(export)
    }

    /// Compare the actual published bytes, including aliases and the owner's prefix.
    pub fn matches_publication(&self, works: &[reference_domain::Reference]) -> Outcome<bool> {
        if self.is_manuscript() || self.ids.is_empty() {
            return Ok(true);
        }
        if works.iter().map(|r| r.id).ne(self.ids.iter().copied()) {
            return Ok(false);
        }
        let output = self.compose(self.export(works)?.content().to_owned())?;
        Ok(digest(output.as_bytes()) == self.digest)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn archived(root: &Path, db: &Path, id: ReferenceId, format: Format) -> Outcome<Self> {
        let store = Store::at(root, db)?;
        let dest = root.join("references").with_extension(format.extension());
        store.create("Paper", &dest, format)?;
        let published = store.publish("Paper", &[id])?;
        let catalog = store.configure(
            published.catalog.active().ok_or(LOCAL)?,
            Setting::Stage(Stage::Archived),
        )?;
        catalog.active().cloned().ok_or(LOCAL)
    }

    /// Collect missing, trashed and renamed references in publication order.
    /// Seeded keys belong to the author and have no local reference ID.
    pub fn stale_keys(&self, db: &Path) -> Outcome<Vec<String>> {
        let current = self
            .verified_references(db)?
            .into_iter()
            .map(|row| row.id)
            .collect::<HashSet<_>>();
        Ok(self
            .ids
            .iter()
            .zip(&self.keys)
            .filter(|(id, _)| !current.contains(id))
            .map(|(_, key)| key.clone())
            .collect())
    }
}
