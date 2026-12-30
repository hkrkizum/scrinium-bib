//! A path mentioned by a selected file is evidence of missing coverage, never
//! permission to open it. Do not enumerate directories or expand globs.

use super::suffix;
use std::{
    collections::{BTreeSet, HashSet},
    fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
};

pub(super) struct Coverage<'a> {
    selected: HashSet<&'a Path>,
    pub(super) omitted: BTreeSet<PathBuf>,
}

impl<'a> Coverage<'a> {
    pub(super) fn new(files: &'a [PathBuf]) -> Self {
        Self {
            selected: files.iter().map(PathBuf::as_path).collect(),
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
        self.require(source.with_file_name(local))?;
        Ok(true)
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
