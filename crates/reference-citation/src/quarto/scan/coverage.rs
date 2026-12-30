//! A path mentioned by a selected file is evidence of missing coverage, never
//! permission to open it. Do not enumerate directories or expand globs.

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
};

/// One selected source's bibliography declaration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Declaration {
    /// Source containing the declaration.
    pub source: PathBuf,
    /// One-based line in the source.
    pub line: usize,
    /// Local path resolved from the source, if supported.
    pub target: Option<PathBuf>,
}

pub(super) fn suffix(path: &Path, suffix: &str) -> bool {
    path.extension()
        .is_some_and(|s| s.eq_ignore_ascii_case(suffix))
}

pub(super) struct Coverage<'a> {
    selected: HashSet<&'a Path>,
    inherits: HashMap<PathBuf, Vec<PathBuf>>,
    pub(super) omitted: BTreeSet<PathBuf>,
}

impl<'a> Coverage<'a> {
    pub(super) fn new(files: &'a [PathBuf]) -> Self {
        Self {
            selected: files.iter().map(PathBuf::as_path).collect(),
            inherits: HashMap::new(),
            omitted: BTreeSet::new(),
        }
    }

    fn require(&mut self, path: PathBuf) -> io::Result<()> {
        if !self.selected.contains(path.as_path()) {
            if self.omitted.len() >= 256 {
                return Err(ErrorKind::FileTooLarge.into());
            }
            self.omitted.insert(path);
        }
        Ok(())
    }

    /// A declared path can be checked against the selection without any I/O.
    pub(super) fn declared(
        &mut self,
        source: &Path,
        value: &str,
        chapter: bool,
    ) -> io::Result<bool> {
        let local = Path::new(value);
        let supported = if chapter {
            suffix(local, "qmd")
        } else {
            suffix(local, "yml") || suffix(local, "yaml")
        };
        if !supported
            || value.len() > 4096
            || value.contains(char::is_control)
            || value.contains(['?', '*', '{', '}', '[', ']'])
            || value.contains("://")
            || value.starts_with("//")
            || value.starts_with(r"\\")
        {
            return Ok(false);
        }
        let path = source.with_file_name(local);
        if !chapter {
            self.dependency(source, &path);
        }
        self.require(path)?;
        Ok(true)
    }

    // Trace declarations only through settings that a chapter actually uses.
    // A selected but unrelated YAML file cannot supply its bibliography.
    fn dependency(&mut self, source: &Path, settings: &Path) {
        if self.selected.contains(settings) {
            self.inherits
                .entry(settings.to_owned())
                .or_default()
                .push(source.to_owned());
        }
    }

    pub(super) fn unverified(
        &self,
        paths: &[PathBuf],
        declarations: &[Declaration],
        expected: &Path,
    ) -> Vec<PathBuf> {
        let mut linked = HashSet::new();
        let mut pending = Vec::new();
        for decl in declarations {
            if decl.target.as_deref() == Some(expected) {
                pending.push(&decl.source);
            }
        }
        while let Some(path) = pending.pop() {
            if linked.insert(path)
                && let Some(users) = self.inherits.get(path)
            {
                pending.extend(users);
            }
        }
        paths
            .iter()
            .filter(|path| suffix(path, "qmd") && !linked.contains(path))
            .cloned()
            .collect()
    }

    /// Look only for conventional metadata names in the chapter directory
    /// and its parent. Stop at the nearest project and do not follow links.
    pub(super) fn inherited(&mut self, chapter: &Path) -> io::Result<()> {
        for dir in chapter.ancestors().skip(1).take(2) {
            if dir.has_root() && dir.parent().is_none() {
                break;
            }
            let mut project = false;
            for file in [
                "_quarto.yml",
                "_quarto.yaml",
                "_metadata.yml",
                "_metadata.yaml",
            ] {
                let path = dir.join(file);
                match fs::symlink_metadata(&path) {
                    Err(error) if error.kind() == ErrorKind::NotFound => continue,
                    Err(error) => return Err(error),
                    Ok(_) => {
                        project |= file.starts_with("_quarto.");
                        self.dependency(chapter, &path);
                        self.require(path)?;
                    }
                }
            }
            if project {
                break;
            }
        }
        Ok(())
    }
}
