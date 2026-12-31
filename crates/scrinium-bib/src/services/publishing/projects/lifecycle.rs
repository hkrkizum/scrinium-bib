//! Project lifecycle and user-authorized relocation.
use super::*;

/// Publication rules for the current writing phase.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) enum Stage {
    /// Citations can update the file on copy.
    #[default]
    Writing,
    /// File changes require an approved review.
    Proof,
    /// The submitted bibliography remains frozen until reopened.
    Archived,
}

const FROZEN: &str = "project-frozen";
const PROOF: &str = "project-proof";
const CONFLICT: &str = "project-moved-conflict";

impl Stage {
    // Check at the actual publication boundary so every path, including
    // automatic refresh and copying an existing citation, enforces the rule.
    pub(super) fn permit_change(self, reviewed: bool) -> Outcome<()> {
        match self {
            Self::Archived => Err(FROZEN),
            Self::Proof if !reviewed => Err(PROOF),
            _ => Ok(()),
        }
    }
}

impl Store {
    pub(super) fn configure(&self, before: &Project, setting: Setting) -> Outcome<Catalog> {
        if !matches!(setting, Setting::Label(..)) {
            before.format.bibliography()?;
        }
        // Registry::track takes this lock before checking project ownership.
        let enable_filter = matches!(setting, Setting::Labeled(true));
        let relocating = matches!(setting, Setting::Relocate(_));
        let _exports = relocating.then(|| self.registry.lock()).transpose()?;
        let _lock = self.lock()?;
        let file = self.catalog_path()?;
        let mut catalog = self.read(&file)?;
        if catalog.waiting(&before.name) {
            return Err("repair36-waiting");
        }
        let index = catalog
            .projects
            .iter()
            .position(|p| p == before)
            .ok_or(CHANGED)?;
        let mut next = before.clone();
        match setting {
            Setting::Label(key, label) => {
                next.stage.permit_change(false)?;
                if !next.keys.contains(&key) || reference_domain::citation_token(&key).is_none() {
                    return Err(KEY);
                }
                if let Some(value) = label {
                    if !reference_domain::valid_citation_label(&value) {
                        return Err("invalid-key");
                    }
                    next.labels.insert(key, value);
                } else {
                    next.labels.remove(&key);
                }
            }
            Setting::Labeled(enabled) => {
                if enabled {
                    next.stage.permit_change(false)?;
                }
                next.labeled = enabled;
            }
            Setting::Auto(enabled) => {
                if enabled {
                    next.stage.permit_change(false)?;
                }
                next.auto = enabled;
            }
            Setting::Stage(stage) => {
                if before.stage == Stage::Archived && stage == Stage::Proof {
                    return Err(FROZEN);
                }
                if stage != Stage::Writing {
                    next.auto = false;
                }
                next.stage = stage;
            }
            Setting::Relocate(path) => {
                next.path = self.destination(&catalog, &path, before.format.bibliography()?)?;
            }
        }
        catalog.projects[index] = next;
        let staged = self.stage(&file, &catalog)?;
        let changed = &catalog.projects[index];
        if relocating {
            // Retain the old seal. Neither the previous location nor the
            // chosen destination is created, updated or removed by this action.
            changed.verify_output().map_err(|_| CONFLICT)?;
            changed.verify_filter()?;
        } else if enable_filter {
            changed.verify_output()?;
            changed.install_filter()?;
        } else if changed.stage == Stage::Archived {
            changed.verify_output()?;
        }
        staged.persist(&file).map_err(|_| LOCAL)?;
        Ok(catalog)
    }

    fn destination(&self, catalog: &Catalog, target: &Path, format: Format) -> Outcome<PathBuf> {
        if !valid_path(target, format) || !target.symlink_metadata().is_ok_and(|m| m.is_file()) {
            return Err(CONFLICT);
        }
        let path = target.canonicalize().map_err(|_| CONFLICT)?;
        if !valid_path(&path, format)
            || self.check_output_path(&path).is_err()
            || catalog.reserved(&path)
            || self
                .registry
                .recover()?
                .iter()
                .any(|link| link.path == path)
        {
            return Err(CONFLICT);
        }
        Ok(path)
    }
}
