//! Local, explicitly approved key bindings. Never change library identifiers.
use super::*;
use reference_domain::Reference;
use std::collections::BTreeMap;

/// A complete set of choices against one inspected set of source files.
#[derive(Debug, Clone, Default, Eq, PartialEq)]
pub(crate) struct Repairs {
    /// Published key to replacement record. None removes only the membership.
    pub(crate) targets: BTreeMap<String, Option<ReferenceId>>,
    /// Explicitly selected read-only inputs, with their inspection digests.
    pub(crate) inputs: Vec<(PathBuf, String)>,
}

impl Repairs {
    pub(super) fn verify(&self) -> Outcome<()> {
        for (path, seal) in &self.inputs {
            unchanged(path, seal).map_err(|_| CHANGED)?;
        }
        Ok(())
    }

    pub(super) fn revise(&self, db: &Path, next: &mut Project) -> Outcome<()> {
        self.verify()?;
        next.stage.permit_change(true)?;
        if self.targets.is_empty() || self.targets.len() > MAX_WORKS {
            return Err(KEY);
        }
        let ids = self
            .targets
            .values()
            .filter_map(|id| *id)
            .collect::<Vec<_>>();
        let records = if ids.is_empty() {
            Vec::new()
        } else {
            SqliteStore::read_selection(db, &ids).map_err(|_| SOURCE)?
        };
        let native = ids.iter().zip(keys(&records)).collect::<HashMap<_, _>>();
        for (key, id) in &self.targets {
            if !quarto::valid_key(key) || next.seed.as_ref().is_some_and(|s| s.keys.contains(key)) {
                return Err(KEY);
            }
            next.bindings.remove(key);
            let index = next.keys.iter().position(|k| k == key);
            match (index, id) {
                (Some(i), None) => {
                    next.ids.remove(i);
                    next.keys.remove(i);
                    next.labels.remove(key);
                }
                (None, None) => return Err(CHANGED),
                (Some(i), Some(id)) => next.ids[i] = *id,
                (None, Some(id)) => {
                    next.ids.push(*id);
                    next.keys.push(key.clone());
                }
            }
            if let Some(id) = id {
                let offered = native.get(id).ok_or(SOURCE)?;
                if offered != key {
                    if reference_domain::citation_token(key).is_some() {
                        return Err(KEY);
                    }
                    next.bindings.insert(key.clone(), offered.clone());
                }
            }
        }
        if !next.consistent() || !next.valid_keys() {
            return Err("project-conflicting-keys");
        }
        if next.is_manuscript() && !next.ids.is_empty() {
            next.word_keys(db, &next.ids)?;
        }
        Ok(())
    }
}

impl Project {
    /// Native key captured when a replacement was approved for this project.
    pub(crate) fn source_key<'a>(&'a self, key: &'a str) -> &'a str {
        self.bindings.get(key).map_or(key, String::as_str)
    }

    pub(super) fn consistent(&self) -> bool {
        let mut ids = HashMap::new();
        let mut names = HashMap::new();
        let published = self.keys.iter().collect::<HashSet<_>>();
        if self
            .bindings
            .keys()
            .any(|key| reference_domain::citation_token(key).is_some() || !published.contains(key))
            || self.labels.iter().any(|(key, value)| {
                !published.contains(key)
                    || reference_domain::citation_token(key).is_none()
                    || !reference_domain::valid_citation_label(value)
            })
        {
            return false;
        }
        for (key, id) in self.keys.iter().zip(&self.ids) {
            let native = self.source_key(key);
            if !quarto::valid_key(native)
                || names.insert(native, id).is_some_and(|old| old != id)
                || ids
                    .insert(id, native)
                    .is_some_and(|old| !self.is_manuscript() || old != native)
            {
                return false;
            }
        }
        self.keys
            .iter()
            .zip(&self.ids)
            .all(|(key, id)| names.get(key.as_str()).is_none_or(|other| *other == id))
    }

    pub(super) fn proof(&self, db: &Path, change: &Change) -> Outcome<Option<Proof>> {
        let Change::Repair(plan) = change else {
            return Ok(None);
        };
        plan.verify()?;
        let records = SqliteStore::read_selection(db, &self.ids).map_err(|_| SOURCE)?;
        let file = self
            .is_manuscript()
            .then(|| file_digest(&self.path))
            .transpose()?;
        Ok(Some(Proof { records, file }))
    }
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub(super) struct Proof {
    pub(super) records: Vec<Reference>,
    file: Option<String>,
}

impl Review {
    /// Reinspect only explicitly selected chapters, never a transfer record.
    pub(crate) fn repair_inputs(&self) -> Option<Vec<PathBuf>> {
        let Change::Repair(plan) = &self.change else {
            return None;
        };
        Some(
            plan.inputs
                .iter()
                .filter(|(path, _)| {
                    path.extension().is_some_and(|ext| {
                        ["qmd", "yml", "yaml"]
                            .iter()
                            .any(|suffix| ext.eq_ignore_ascii_case(suffix))
                    })
                })
                .map(|(path, _)| path.clone())
                .collect(),
        )
    }

    /// Explicitly show every affected binding even when the output text is identical.
    pub(crate) fn decisions(&self) -> Vec<String> {
        let (Change::Repair(plan), Some(proof)) = (&self.change, &self.proof) else {
            return Vec::new();
        };
        let records = proof
            .records
            .iter()
            .map(|r| (r.id, r))
            .collect::<HashMap<_, _>>();
        plan.targets
            .iter()
            .map(|(key, id)| {
                let Some(work) = id.and_then(|id| records.get(&id)) else {
                    return format!("- {key}");
                };
                let b = &work.bibliography;
                format!(
                    "{} -> {}  {}  {}  {}",
                    key,
                    work.citation_key.as_str(),
                    b.title,
                    b.year.map(|y| y.to_string()).unwrap_or_default(),
                    b.doi.as_deref().unwrap_or_default()
                )
            })
            .collect()
    }
}

/// Fingerprint a regular, user-selected document for a later repair.
pub(crate) fn fingerprint(path: &Path) -> Outcome<String> {
    file_digest(path)
}
