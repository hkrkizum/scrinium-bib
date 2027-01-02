//! A saved manuscript is an input only. Membership lives exclusively in the
//! local catalog. It is safe for the author to save a new revision between copies.
use super::*;

pub(super) const MANUSCRIPT: &str = "project-word-path-error";
pub(super) const SYNTAX: &str = "project-syntax-error";

/// Keep the legacy plain JSON format names and distinguish manuscript inputs from
/// all formats that can be written to by Quarto.
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
pub enum ProjectFormat {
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
    pub fn manuscript(path: &Path) -> Option<Self> {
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

    pub(super) fn accepts(self, syntax: &Syntax) -> bool {
        if self.is_manuscript() {
            syntax.valid()
        } else {
            *syntax == Syntax::Pandoc
        }
    }

    /// Short destination label for the project picker.
    pub fn label(self) -> &'static str {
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
pub fn create_manuscript_with(
    db: &Path,
    name: &str,
    path: &Path,
    syntax: Syntax,
) -> Outcome<Catalog> {
    let format = ProjectFormat::manuscript(path).ok_or(MANUSCRIPT)?;
    if !syntax.valid() {
        return Err(SYNTAX);
    }
    let doc = reference_word_docx::Document::open_with(path, &syntax).map_err(opening_error)?;
    let info = doc.inventory();
    if !info.citations.is_empty()
        || info.bibliography.is_some()
        || info.state.is_some()
        || !info.sources.is_empty()
    {
        return Err("project-word-managed");
    }
    Store::at(&config::config_dir(), db)?.enroll(name, path, format, None, syntax)
}

/// Change how one manuscript is read and copied without editing the source.
pub fn set_syntax(db: &Path, expected: &Project, syntax: Syntax) -> Outcome<Catalog> {
    Store::at(&config::config_dir(), db)?.set_syntax(expected, syntax)
}

impl Store {
    pub(super) fn set_syntax(&self, expected: &Project, syntax: Syntax) -> Outcome<Catalog> {
        if !expected.is_manuscript() || !syntax.valid() {
            return Err(SYNTAX);
        }
        let _lock = self.lock()?;
        let file = self.catalog_path()?;
        let mut catalog = self.read(&file)?;
        if !catalog.projects.contains(expected) {
            return Err(CHANGED);
        }
        let mut next = expected.clone();
        next.syntax = syntax;
        // Reject a longer delimiter if any existing key no longer fits.
        let entries = next.word_entries()?;
        next.digest = digest(entries.as_bytes());
        self.write_output(&file, &mut catalog, next, &entries, None)?;
        Ok(catalog)
    }
}

pub(super) fn regular_manuscript(path: &Path, format: ProjectFormat) -> bool {
    ProjectFormat::manuscript(path) == Some(format)
        && path.symlink_metadata().is_ok_and(|m| m.is_file())
        && path.canonicalize().is_ok_and(|canonical| canonical == path)
}

impl Project {
    /// True only for manuscript inputs that cannot receive file writes.
    pub fn is_manuscript(&self) -> bool {
        self.format.is_manuscript()
    }

    pub(super) fn valid_target(&self) -> bool {
        if !self.format.accepts(&self.syntax) {
            return false;
        }
        match self.format {
            ProjectFormat::Word | ProjectFormat::Odt => {
                ProjectFormat::manuscript(&self.path) == Some(self.format)
                    && !self.auto
                    && self.stage == Stage::Writing
                    && self.seed.is_none()
                    && self.word_identity.as_ref().is_some_and(|id| {
                        id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())
                    })
                    && self
                        .word_entries()
                        .is_ok_and(|entries| self.digest == digest(entries.as_bytes()))
            }
            ProjectFormat::Quarto(format) => {
                self.word_identity.is_none() && valid_path(&self.path, format)
            }
        }
    }

    /// Format selected keys using the same grammar as manuscript preview.
    pub fn citation(&self, keys: &[String], locator: Option<&str>) -> Outcome<String> {
        if keys.is_empty() {
            return Err(SOURCE);
        }
        if locator.is_some_and(|s| keys.len() != 1 || !reference_word_docx::draft::valid_locator(s))
        {
            return Err("project-invalid-page");
        }
        if self.is_manuscript() {
            return self
                .syntax
                .format(keys, locator)
                .map_err(|_| "project-word-length");
        }
        // Quarto has no manuscript marker length or group size cap.
        Ok(match locator {
            Some(page) => format!("[@{}, {page}]", keys[0]),
            None => quarto::citation(keys),
        })
    }

    /// Resolve fresh labels from one read snapshot. Published bytes and the
    /// manuscript membership seal never depend on these presentation hints.
    pub fn citation_for(
        &self,
        db: &Path,
        keys: &[String],
        locator: Option<&str>,
    ) -> Outcome<String> {
        self.verify_filter()?;
        if !self.labeled && !self.is_manuscript() {
            return self.citation(keys, locator);
        }
        let index = self.keys.iter().zip(&self.ids).collect::<HashMap<_, _>>();
        let ids = keys
            .iter()
            .filter_map(|k| index.get(k).copied().copied())
            .collect::<Vec<_>>();
        if ids.is_empty() {
            // A pre-existing bibliography prefix belongs to its author.
            return self.citation(keys, locator);
        }
        let works = SqliteStore::read_selection(db, &ids).map_err(|_| SOURCE)?;
        if works.len() != keys.len() {
            return Err(KEY);
        }
        let labels = keys
            .iter()
            .zip(works)
            .map(|(key, work)| {
                if self.source_key(key) != work.citation_key.publication() {
                    return Err(KEY);
                }
                Ok(self
                    .labels
                    .get(key)
                    .cloned()
                    .unwrap_or_else(|| work.citation_key.label().to_owned()))
            })
            .collect::<Outcome<Vec<_>>>()?;
        if self.is_manuscript() {
            self.citation(keys, locator)?;
            return self
                .syntax
                .format_labeled(keys, &labels, locator)
                .map_err(|_| "project-word-length");
        }
        let rendered = keys
            .iter()
            .zip(labels)
            .map(|(key, label)| {
                let token = quarto::annotate(key, &label);
                if token == *key {
                    token
                } else {
                    format!("{{{token}}}")
                }
            })
            .collect::<Vec<_>>();
        self.citation(&rendered, locator)
    }

    pub(super) fn word_entries(&self) -> Outcome<String> {
        let mut entries = String::new();
        for key in &self.keys {
            entries.push_str(&self.citation(std::slice::from_ref(key), None)?);
            entries.push('\n');
        }
        Ok(entries)
    }

    /// Check the displayed key against the exact output or its current Word source.
    pub fn verify_registered(&self, db: &Path, key: &str) -> Outcome<()> {
        self.verify_identity(db)?;
        self.verify_output()?;
        if self.is_manuscript() {
            let index = self.keys.iter().position(|item| item == key).ok_or(KEY)?;
            self.word_keys(db, &[*self.ids.get(index).ok_or(KEY)?])?;
        } else if !self.published_keys().any(|item| item == key) {
            return Err(KEY);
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
        let known = self
            .ids
            .iter()
            .zip(self.keys.iter().map(|k| self.source_key(k)))
            .collect::<HashMap<_, _>>();
        for (work, key) in works.iter().zip(&offered) {
            if known.get(&work.id).is_some_and(|prior| *prior != key) {
                return Err(KEY);
            }
            reference_word::protocol::Work::new(identity, work)
                .map_err(|_| "project-word-metadata")?;
        }
        if !snapshot::unchanged(db, &works) {
            return Err(SOURCE);
        }
        Ok(unique.into_iter().zip(offered).collect())
    }

    /// Reject a catalog whose recorded Office identity belongs to another library.
    pub fn verify_identity(&self, db: &Path) -> Outcome<()> {
        if self.is_manuscript()
            && self.word_identity.as_ref()
                != Some(&SqliteStore::word_identity(db).map_err(|_| LIBRARY)?)
        {
            return Err(LIBRARY);
        }
        Ok(())
    }
}
