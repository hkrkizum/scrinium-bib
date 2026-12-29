//! A saved manuscript is an input only. Membership lives exclusively in the
//! local catalog. It is safe for the author to save a new revision between copies.
use super::*;

pub(super) const MANUSCRIPT: &str = "project-word-path-error";

/// Keep the legacy plain JSON format names and distinguish manuscript inputs from
/// all formats that can be written to by Quarto.
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) enum ProjectFormat {
    /// Existing read-only manuscript.
    #[serde(rename = "word")]
    Word,
    /// OpenDocument Text manuscript.
    #[serde(rename = "odt")]
    Odt,
    /// Existing serialized bibliography dialects, without an extra tag.
    #[serde(untagged)]
    Quarto(Format),
}

impl ProjectFormat {
    /// Infer the registered format from an absolute local draft path.
    pub(crate) fn manuscript(path: &Path) -> Option<Self> {
        if !path.is_absolute() {
            return None;
        }
        let ext = path.extension()?;
        if ext.eq_ignore_ascii_case("docx") {
            Some(Self::Word)
        } else if ext.eq_ignore_ascii_case("odt") {
            Some(Self::Odt)
        } else {
            None
        }
    }

    pub(super) fn is_manuscript(self) -> bool {
        matches!(self, Self::Word | Self::Odt)
    }

    /// Short destination label for the project picker.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Word => "DOCX",
            Self::Odt => "ODT",
            Self::Quarto(format) => format.label(),
        }
    }

    pub(super) fn bibliography(self) -> Outcome<Format> {
        match self {
            Self::Word | Self::Odt => Err(MANUSCRIPT),
            Self::Quarto(format) => Ok(format),
        }
    }
}

pub(super) fn opening_error(error: reference_word_docx::Error) -> &'static str {
    use reference_word_docx::Error;
    match error {
        Error::Foreign => "project-word-managed",
        Error::TooLarge => "project-document-large",
        Error::Unsupported => "project-document-unsupported",
        Error::Invalid => "project-document-invalid",
        _ => MANUSCRIPT,
    }
}

/// Create and activate a read-only manuscript project. Check the package once at enrollment.
/// Copies thereafter only check the input path; the formatter independently
/// opens each saved revision and verifies it before producing an output.
pub(crate) fn create_manuscript(db: &Path, name: &str, path: &Path) -> Outcome<Catalog> {
    let format = ProjectFormat::manuscript(path).ok_or(MANUSCRIPT)?;
    let doc = reference_word_docx::Document::open(path).map_err(opening_error)?;
    let info = doc.inventory();
    if !info.citations.is_empty()
        || info.bibliography.is_some()
        || info.state.is_some()
        || !info.sources.is_empty()
    {
        return Err("project-word-managed");
    }
    Store::at(&config::config_dir(), db)?.enroll(name, path, format, None)
}

pub(super) fn regular_manuscript(path: &Path, format: ProjectFormat) -> bool {
    ProjectFormat::manuscript(path) == Some(format)
        && path.symlink_metadata().is_ok_and(|m| m.is_file())
        && path.canonicalize().is_ok_and(|canonical| canonical == path)
}

impl Project {
    /// True only for manuscript inputs that cannot receive file writes.
    pub(crate) fn is_manuscript(&self) -> bool {
        self.format.is_manuscript()
    }

    pub(super) fn valid_target(&self) -> bool {
        match self.format {
            ProjectFormat::Word | ProjectFormat::Odt => {
                ProjectFormat::manuscript(&self.path) == Some(self.format)
                    && !self.auto
                    && self.stage == Stage::Writing
                    && self.seed.is_none()
                    && self.word_identity.as_ref().is_some_and(|id| {
                        id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())
                    })
                    && self.digest == digest(self.word_entries().as_bytes())
            }
            ProjectFormat::Quarto(format) => {
                self.word_identity.is_none() && valid_path(&self.path, format)
            }
        }
    }

    pub(super) fn word_entries(&self) -> String {
        self.keys.iter().map(|key| format!("@{key}\n")).collect()
    }

    /// Check the displayed key against the exact output or its current Word source.
    pub(crate) fn verify_registered(&self, db: &Path, key: &str) -> Outcome<()> {
        self.verify_identity(db)?;
        self.verify_output()?;
        if self.is_manuscript() {
            let index = self.keys.iter().position(|item| item == key).ok_or(KEY)?;
            self.word_keys(db, &[self.ids[index]])?;
        }
        Ok(())
    }

    pub(super) fn word_keys(
        &self,
        db: &Path,
        ids: &[ReferenceId],
    ) -> Outcome<HashMap<ReferenceId, String>> {
        let identity = self.word_identity.as_deref().ok_or(LIBRARY)?;
        let mut seen = HashSet::new();
        let unique = ids
            .iter()
            .copied()
            .filter(|id| seen.insert(*id))
            .collect::<Vec<_>>();
        let works = SqliteStore::read_selection(db, &unique).map_err(|_| SOURCE)?;
        let offered = keys(&works);
        let known = self.ids.iter().zip(&self.keys).collect::<HashMap<_, _>>();
        for (work, key) in works.iter().zip(&offered) {
            if known.get(&work.id).is_some_and(|prior| *prior != key) {
                return Err(KEY);
            }
            if key.len() + 3 > reference_word_docx::draft::MAX_MARKER_BYTES {
                return Err("project-word-length");
            }
            reference_word::protocol::Work::new(identity, work)
                .map_err(|_| "project-word-metadata")?;
        }
        if !writing::unchanged(db, &works) {
            return Err(SOURCE);
        }
        Ok(unique.into_iter().zip(offered).collect())
    }

    /// Reject a catalog whose recorded Office identity belongs to another library.
    pub(crate) fn verify_identity(&self, db: &Path) -> Outcome<()> {
        if self.is_manuscript()
            && self.word_identity.as_ref()
                != Some(&SqliteStore::word_identity(db).map_err(|_| LIBRARY)?)
        {
            return Err(LIBRARY);
        }
        Ok(())
    }
}
