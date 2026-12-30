//! Offline CSL catalog. An index references immutable, content-addressed CSL
//! originals; the only publication step is replacing the complete index.

mod model;
mod store;
mod xml;

use self::model::{Index, Objects, digest, invalid};
pub use self::model::{Resolved, StyleInfo};
pub use self::store::valid_revision;

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::OnceLock,
};

use crate::{BUILTINS, LOCALES, Result, validation};
use serde_json::json;

const PERSONAL_PREFIX: &str = "urn:scrinium:style:";
pub(crate) const MAX_BATCH: usize = 128;
pub(crate) const MAX_BATCH_BYTES: usize = 16 * 1024 * 1024;

/// Validate an incoming style before trusting its ID or parent reference.
pub(crate) fn inspect_xml(text: &str) -> Result<StyleInfo> {
    xml::parse(text, false)
}

/// Identify the namespace reserved for locally generated independent copies.
pub fn is_personal_id(id: &str) -> bool {
    id.strip_prefix(PERSONAL_PREFIX).is_some_and(valid_revision)
}

enum Origin {
    Local,
    Editor,
    Public,
}

fn bounded_xml(text: &str) -> Result<String> {
    if text.len() > validation::MAX_BYTES {
        return Err(invalid("CSL exceeds 1 MiB"));
    }
    Ok(text.to_owned())
}

/// One proposed addition or change, presented before publishing a batch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// Prior version, or None for a new ID.
    pub previous: Option<StyleInfo>,
    /// Proposed version.
    pub next: StyleInfo,
    /// IDs of affected dependent styles.
    pub children: Vec<String>,
}

/// Verified staged data. Dropping this value cancels the whole import.
#[derive(Clone, Debug)]
pub struct ImportPlan {
    /// Review metadata. Identical existing originals are omitted.
    pub changes: Vec<Change>,
    base: Index,
    next: Catalog,
    pending: Objects,
    conflict: bool,
}

impl ImportPlan {
    /// Resolve proposed styles, including parents from this batch, for trial rendering.
    pub fn resolve(&self, id: &str) -> Result<Resolved> {
        self.next.resolve_with(id, &self.pending)
    }
}

fn builtins() -> Result<&'static [StyleInfo]> {
    static LIST: OnceLock<std::result::Result<Vec<StyleInfo>, String>> = OnceLock::new();
    LIST.get_or_init(|| {
        BUILTINS
            .iter()
            .map(|xml| xml::parse(xml, true).map_err(|e| e.to_string()))
            .collect()
    })
    .as_deref()
    .map_err(|message| invalid(message.clone()))
}

/// Local catalog without any dependency on a library database or application settings.
#[derive(Clone, Debug)]
pub struct Catalog {
    root: PathBuf,
    index: Index,
    styles: Vec<StyleInfo>,
}

impl Catalog {
    /// Load the lightweight index. User XML is checked on demand.
    pub fn open(root: impl AsRef<Path>) -> Result<Self> {
        let root = std::path::absolute(root)?;
        let index = store::load(&root)?;
        Self::build(root, index)
    }

    fn build(root: PathBuf, index: Index) -> Result<Self> {
        if index.version != 1 {
            return Err(invalid("Unsupported CSL catalog version"));
        }
        let mut styles = builtins()?.to_vec();
        for (id, revisions) in &index.revisions {
            if !validation::valid_id(id)
                || builtins()?.iter().any(|item| item.id == *id)
                || revisions.iter().any(|item| {
                    item.builtin || item.id != *id || !store::valid_revision(&item.revision)
                })
            {
                return Err(invalid("Invalid CSL catalog entry"));
            }
            styles.push(
                revisions
                    .first()
                    .ok_or_else(|| invalid("Missing CSL revision"))?
                    .clone(),
            );
        }
        let parents: BTreeMap<_, _> = styles
            .iter()
            .filter(|s| s.parent.is_none())
            .map(|s| (s.id.clone(), s.clone()))
            .collect();
        for item in &mut styles {
            if let Some(id) = &item.parent {
                let parent = parents.get(id).ok_or_else(|| {
                    invalid(format!("{} requires independent parent {id}", item.title))
                })?;
                if item.fields.is_empty() {
                    item.fields.clone_from(&parent.fields);
                }
                item.format = item.format.take().or_else(|| parent.format.clone());
                item.locale = item.locale.take().or_else(|| parent.locale.clone());
            }
        }
        Ok(Self {
            root,
            index,
            styles,
        })
    }

    /// Installed styles, bundled styles first.
    pub fn styles(&self) -> &[StyleInfo] {
        &self.styles
    }

    /// Exact local ID lookup, without network access or fallback.
    pub fn get(&self, id: &str) -> Option<&StyleInfo> {
        self.styles.iter().find(|s| s.id == id)
    }

    fn required(&self, id: &str) -> Result<&StyleInfo> {
        self.get(id)
            .ok_or_else(|| invalid(format!("Missing CSL style {id}")))
    }

    fn original(&self, id: &str, pending: &Objects) -> Result<String> {
        let info = self.required(id)?;
        if info.builtin {
            return builtins()?
                .iter()
                .zip(BUILTINS)
                .find(|(s, _)| s.id == id)
                .map(|(_, xml)| (*xml).to_owned())
                .ok_or_else(|| invalid("Missing bundled CSL"));
        }
        if let Some(xml) = pending.get(&info.revision) {
            return Ok(xml.clone());
        }
        let entry = self
            .index
            .revisions
            .get(id)
            .and_then(|v| v.first())
            .ok_or_else(|| invalid("Missing CSL revision"))?;
        store::read_object(&self.root, entry)
    }

    /// Resolve the active XML for rendering. Never substitute another style.
    pub fn resolve(&self, id: &str) -> Result<Resolved> {
        self.resolve_with(id, &Objects::new())
    }

    fn resolve_with(&self, id: &str, pending: &Objects) -> Result<Resolved> {
        let info = self.required(id)?.clone();
        let mut xml = self.original(id, pending)?;
        let mut revision = info.revision.clone();
        if let Some(parent) = &info.parent {
            let source = self.original(parent, pending)?;
            xml = xml::with_locale(source, info.locale.as_deref())?;
            revision = digest(&format!("{revision}{}", self.required(parent)?.revision));
        }
        Ok(Resolved {
            info,
            xml,
            revision,
        })
    }

    /// Prior revisions only, newest first.
    pub fn history(&self, id: &str) -> Result<Vec<StyleInfo>> {
        self.required(id)?;
        Ok(self
            .index
            .revisions
            .get(id)
            .into_iter()
            .flatten()
            .skip(1)
            .cloned()
            .collect())
    }

    /// Read and validate a local batch in memory. File order is irrelevant.
    pub fn stage(&self, files: &[PathBuf]) -> Result<ImportPlan> {
        self.prepare(files.iter().map(|p| store::read_style(p)), Origin::Local)
    }

    /// Validate downloaded originals and their parents together without
    /// publishing them or permitting remote writes to a personal style ID.
    pub fn stage_xml(&self, xml: &[String]) -> Result<ImportPlan> {
        self.prepare(xml.iter().map(|text| bounded_xml(text)), Origin::Public)
    }

    /// Review an unsaved draft or a revision of a personal independent style.
    /// Existing public styles must first be copied with [Self::draft].
    pub fn stage_edit(&self, xml: &str) -> Result<ImportPlan> {
        self.prepare(std::iter::once(bounded_xml(xml)), Origin::Editor)
    }

    fn prepare(
        &self,
        files: impl ExactSizeIterator<Item = Result<String>>,
        origin: Origin,
    ) -> Result<ImportPlan> {
        if !(1..=MAX_BATCH).contains(&files.len()) {
            return Err(invalid("Select 1 to 128 CSL files"));
        }
        let mut index = self.index.clone();
        let mut seen = BTreeMap::new();
        let mut pending = Objects::new();
        let mut size = 0;
        for raw in files {
            let raw = raw?;
            size += raw.len();
            if size > MAX_BATCH_BYTES {
                return Err(invalid("CSL batch exceeds 16 MiB"));
            }
            let item = inspect_xml(&raw)?;
            match origin {
                Origin::Editor if !is_personal_id(&item.id) || item.parent.is_some() => {
                    return Err(invalid("Only personal independent styles can be edited"));
                }
                Origin::Public if item.id.starts_with(PERSONAL_PREFIX) => {
                    return Err(invalid("Public CSL cannot replace personal styles"));
                }
                _ => (),
            }
            if let Some(earlier) = seen.insert(item.id.clone(), item.revision.clone()) {
                if earlier != item.revision {
                    return Err(invalid(format!("Conflicting CSL files for {}", item.id)));
                }
                continue;
            }
            if let Some(previous) = self.get(&item.id) {
                if previous.revision == item.revision {
                    continue;
                }
                if previous.builtin {
                    return Err(invalid(format!("Protected bundled CSL: {}", item.title)));
                }
            }
            pending.insert(item.revision.clone(), raw);
            let revisions = index.revisions.entry(item.id.clone()).or_default();
            revisions.retain(|old| old.revision != item.revision);
            revisions.insert(0, item);
        }
        let next = Self::build(self.root.clone(), index)?;
        let mut changes = Vec::new();
        for item in &next.styles {
            if !pending.contains_key(&item.revision) {
                continue;
            }
            let children = next
                .styles
                .iter()
                .filter(|s| s.parent.as_ref() == Some(&item.id))
                .map(|s| s.id.clone())
                .collect();
            changes.push(Change {
                previous: self.get(&item.id).cloned(),
                next: item.clone(),
                children,
            });
        }
        let conflict = changes.iter().any(|item| item.previous.is_some());
        let plan = ImportPlan {
            changes,
            base: self.index.clone(),
            next,
            pending,
            conflict,
        };
        for change in &plan.changes {
            plan.resolve(&change.next.id)?;
        }
        Ok(plan)
    }

    /// Publish exactly the reviewed originals if the catalog has not changed.
    pub fn apply(&mut self, plan: ImportPlan, confirm: bool) -> Result<()> {
        if plan.next.root != self.root || self.index != plan.base {
            return Err(invalid("Stale CSL import"));
        }
        if plan.conflict && !confirm {
            return Err(invalid("CSL update requires confirmation"));
        }
        if !plan.pending.is_empty() {
            self.publish(plan.next, &plan.pending)?;
        }
        Ok(())
    }

    fn publish(&mut self, mut next: Self, pending: &Objects) -> Result<()> {
        next.index.generation = self
            .index
            .generation
            .checked_add(1)
            .ok_or_else(|| invalid("CSL generation exhausted"))?;
        store::publish(&self.root, &self.index, &next.index, pending)?;
        *self = next;
        Ok(())
    }

    /// Stage a historical revision through the normal preview/confirmation flow.
    pub fn stage_rollback(&self, id: &str, revision: &str) -> Result<ImportPlan> {
        let old = self
            .history(id)?
            .into_iter()
            .find(|r| r.revision == revision)
            .ok_or_else(|| invalid("Unknown prior CSL revision"))?;
        let raw = store::read_object(&self.root, &old)?;
        self.prepare(std::iter::once(Ok(raw)), Origin::Local)
    }

    /// Promote a checked previous revision, keeping the displaced version available.
    pub fn rollback(&mut self, id: &str, revision: &str) -> Result<()> {
        self.apply(self.stage_rollback(id, revision)?, true)
    }

    /// Return a new independent personal copy without writing a file or
    /// changing the catalog. A child contributes its effective locale.
    pub fn draft(&self, id: &str, title: &str) -> Result<Resolved> {
        let (id, plan) = self.stage_copy(id, title)?;
        plan.resolve(&id)
    }

    fn stage_copy(&self, id: &str, title: &str) -> Result<(String, ImportPlan)> {
        let title = title.trim();
        if title.is_empty()
            || title.len() > 512
            || title.chars().any(char::is_control)
            || self
                .styles
                .iter()
                .any(|s| s.title.eq_ignore_ascii_case(title))
        {
            return Err(invalid("Provide a distinct CSL title"));
        }
        let source = self.resolve(id)?;
        let new_id = format!(
            "{PERSONAL_PREFIX}{}",
            digest(&format!(
                "{}:{}:{title}",
                source.revision, self.index.generation
            ))
        );
        if self.get(&new_id).is_some() {
            return Err(invalid("Personal CSL ID already in use"));
        }
        let raw = xml::duplicate(&source, title, &new_id)?;
        let plan = self.prepare(std::iter::once(Ok(raw)), Origin::Editor)?;
        Ok((new_id, plan))
    }

    /// Create and publish a standalone personal style.
    pub fn duplicate(&mut self, id: &str, title: &str) -> Result<StyleInfo> {
        let (new_id, plan) = self.stage_copy(id, title)?;
        self.apply(plan, false)?;
        Ok(self.required(&new_id)?.clone())
    }

    /// Remove an unused personal style. Caller supplies all protected default IDs.
    pub fn delete(&mut self, id: &str, protected: &[String]) -> Result<()> {
        if self.required(id)?.builtin || protected.iter().any(|p| p == id) {
            return Err(invalid(format!("Protected CSL style: {id}")));
        }
        if let Some(child) = self.styles.iter().find(|s| s.parent.as_deref() == Some(id)) {
            return Err(invalid(format!("{} requires parent {id}", child.title)));
        }
        let mut index = self.index.clone();
        index.revisions.remove(id);
        self.publish(Self::build(self.root.clone(), index)?, &Objects::new())
    }

    /// Write a portable folder containing originals, required parent, locales
    /// and provenance. Returns the primary CSL path for external editing.
    pub fn export(&self, id: &str, destination: &Path) -> Result<PathBuf> {
        let resolved = self.resolve(id)?;
        let source = resolved
            .info
            .parent
            .as_deref()
            .map(|p| self.required(p))
            .transpose()?;
        // A dependent style exports its untouched original and independent parent,
        // never the locale-adjusted XML used to render a citation.
        let (style, parent) = if let Some(info) = source {
            let pending = Objects::new();
            (
                self.original(id, &pending)?,
                Some(self.original(&info.id, &pending)?),
            )
        } else {
            (resolved.xml, None)
        };
        let mut files = BTreeMap::new();
        files.insert("style.csl".into(), style.as_str());
        if let Some(xml) = parent.as_deref() {
            files.insert("parent.csl".into(), xml);
        }
        let mut locales = BTreeMap::new();
        for (tag, xml) in LOCALES {
            let name = format!("locales-{tag}.xml");
            files.insert(name.clone(), *xml);
            locales.insert(name, digest(xml));
        }
        files.insert("NOTICE.txt".into(), include_str!("../assets/NOTICE.txt"));
        let record = json!({
            "version": 1, "style": resolved.info, "parent": source, "locales": locales,
            "effectiveRevision": resolved.revision,
            "attribution": "See NOTICE.txt and the original CSL info sections for authors, contributors, sources and licenses."
        });
        let manifest = serde_json::to_string_pretty(&record)
            .map_err(|_| invalid("Cannot encode CSL provenance"))?;
        files.insert("provenance.json".into(), &manifest);
        Ok(store::export(destination, &files)?.join("style.csl"))
    }
}
