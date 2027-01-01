//! Existing entries stay outside the library. Only keys and a seal for the
//! original bytes are stored. The editable suffix belongs to this project.

use super::super::destination::EXTERNAL;
use super::*;
use reference_citation::quarto::existing;
use std::io::Read;

const INVALID: &str = "project-seed-invalid";

/// Approved baseline. The preview binds approval to a single location and
/// format. The persisted project holds those fields once it is established.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Seed {
    /// Original keys in source order, never inferred library identities.
    pub(crate) keys: Vec<String>,
    pub(super) digest: String,
    len: usize,
    #[serde(skip)]
    pub(super) preview: Option<(PathBuf, Format)>,
}

fn read(path: &Path) -> Outcome<String> {
    let info = path.symlink_metadata().map_err(|_| EXTERNAL)?;
    if !info.is_file() || info.len() > existing::MAX_BYTES as u64 {
        return Err(INVALID);
    }
    let mut data = String::new();
    fs::File::open(path)
        .map_err(|_| EXTERNAL)?
        .take(existing::MAX_BYTES as u64 + 1)
        .read_to_string(&mut data)
        .map_err(|_| INVALID)?;
    if data.len() > existing::MAX_BYTES {
        return Err(INVALID);
    }
    Ok(data)
}

/// Validate an existing bibliography without creating a library binding.
pub(crate) fn inspect(path: &Path, format: Format) -> Outcome<Seed> {
    if !valid_path(path, format) || !path.symlink_metadata().is_ok_and(|m| m.is_file()) {
        return Err(INVALID);
    }
    let path = path.canonicalize().map_err(|_| EXTERNAL)?;
    let data = read(&path)?;
    let keys = existing::keys(format, &data).map_err(|_| INVALID)?;
    if keys.len() > MAX_WORKS {
        return Err("project-limit");
    }
    Ok(Seed {
        keys,
        digest: digest(data.as_bytes()),
        len: data.len(),
        preview: Some((path, format)),
    })
}

/// Authorize a previously inspected file without rewriting its contents.
pub(crate) fn adopt(
    db: &Path,
    name: &str,
    path: &Path,
    format: Format,
    seed: &Seed,
) -> Outcome<Catalog> {
    Store::at(&config::config_dir(), db)?.adopt(name, path, format, seed)
}

impl Store {
    pub(super) fn adopt(
        &self,
        name: &str,
        path: &Path,
        format: Format,
        seed: &Seed,
    ) -> Outcome<Catalog> {
        let mut current = inspect(path, format)?;
        if current != *seed {
            return Err(EXTERNAL);
        }
        let (path, _) = current.preview.take().ok_or(INVALID)?;
        self.enroll(
            name,
            &path,
            ProjectFormat::Quarto(format),
            Some(current),
            Syntax::Pandoc,
        )
    }

    // Keep local configuration, all libraries' export registrations, and
    // the database out of the selectable bibliography namespace.
    pub(super) fn check_output_path(&self, path: &Path) -> Outcome<()> {
        let root = self
            .registry
            .file
            .parent()
            .and_then(Path::parent)
            .ok_or(LOCAL)?;
        let profile = root.canonicalize().map_err(|_| LOCAL)?;
        let internal = [
            "projects",
            "exports",
            "backup-history",
            "styles",
            "style-repository.json",
        ];
        if path == self.registry.db
            || path == self.registry.file
            || path
                .strip_prefix(&profile)
                .ok()
                .and_then(|p| p.components().next())
                .is_some_and(|part| {
                    internal
                        .iter()
                        .any(|name| part.as_os_str().eq_ignore_ascii_case(name))
                })
        {
            return Err("quarto-exists");
        }
        Ok(())
    }
}

impl Seed {
    /// Fingerprint of the original, author-owned entries only.
    pub(crate) fn fingerprint(&self) -> &str {
        &self.digest
    }
}

impl Project {
    /// Total bibliography size, including author-owned records.
    pub(crate) fn count(&self) -> usize {
        self.ids.len() + self.seed.as_ref().map_or(0, |s| s.keys.len())
    }

    /// Quarto identifiers in file order, including adopted entries.
    pub(crate) fn all_keys(&self) -> Vec<String> {
        self.seed
            .iter()
            .flat_map(|s| &s.keys)
            .chain(&self.keys)
            .cloned()
            .collect()
    }

    /// Confirm a read-only report still refers to the last published bytes.
    pub(crate) fn verify_output(&self) -> Outcome<()> {
        if self.is_manuscript() {
            return word::regular_manuscript(&self.path, self.format)
                .then_some(())
                .ok_or(word::MANUSCRIPT);
        }
        unchanged(&self.path, &self.digest)
    }

    pub(super) fn valid_keys(&self) -> bool {
        if self
            .seed
            .as_ref()
            .is_some_and(|s| s.preview.is_some() || s.len > existing::MAX_BYTES)
        {
            return false;
        }
        let mut seen = HashSet::new();
        self.all_keys().into_iter().all(|key| {
            quarto::valid_key(&key)
                && seen.insert(if self.format == ProjectFormat::Quarto(Format::BibTex) {
                    key.to_ascii_lowercase()
                } else {
                    key
                })
        })
    }

    pub(super) fn compose(&self, managed: String) -> Outcome<String> {
        let Some(seed) = &self.seed else {
            return Ok(managed);
        };
        let current = read(&self.path)?;
        if digest(current.as_bytes()) != self.digest {
            return Err(EXTERNAL);
        }
        let original = existing::baseline(self.format.bibliography()?, &current, seed.len)
            .map_err(|_| LOCAL)?;
        if digest(original.as_bytes()) != seed.digest
            || existing::keys(self.format.bibliography()?, &original).map_err(|_| LOCAL)?
                != seed.keys
        {
            return Err(LOCAL);
        }
        existing::merge(self.format.bibliography()?, &original, &managed).map_err(|_| KEY)
    }
}
