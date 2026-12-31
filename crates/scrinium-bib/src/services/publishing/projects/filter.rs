//! Install the opt-in Quarto filter without replacing local files or modifying YAML.
use super::{Outcome, Project};
use reference_citation::quarto::FILTER_LUA;
use std::{
    fs,
    io::{self, Write},
};

const ERROR: &str = "project-labels-error";
const SCRIPT: &str = "scrinium.lua";

impl Project {
    pub(super) fn install_filter(&self) -> Outcome<()> {
        let path = self.path.with_file_name(SCRIPT);
        let folder = path.parent().ok_or(ERROR)?;
        if folder.canonicalize().map_err(|_| ERROR)? != folder {
            return Err(ERROR);
        }
        match path.symlink_metadata() {
            Ok(_) => return self.verify_filter(),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(_) => return Err(ERROR),
        }
        let mut staged = tempfile::NamedTempFile::new_in(folder).map_err(|_| ERROR)?;
        staged.write_all(FILTER_LUA.as_bytes()).map_err(|_| ERROR)?;
        staged.as_file().sync_all().map_err(|_| ERROR)?;
        if let Err(e) = staged.persist_noclobber(path)
            && e.error.kind() != io::ErrorKind::AlreadyExists
        {
            return Err(ERROR);
        }
        self.verify_filter()
    }

    /// Refuse labeled copies if the installed script has disappeared or changed.
    pub(crate) fn verify_filter(&self) -> Outcome<()> {
        if !self.labeled {
            return Ok(());
        }
        let path = self.path.with_file_name(SCRIPT);
        let meta = path.symlink_metadata().map_err(|_| ERROR)?;
        if !meta.is_file()
            || meta.len() != FILTER_LUA.len() as u64
            || path.canonicalize().map_err(|_| ERROR)? != path
            || fs::read(path).map_err(|_| ERROR)? != FILTER_LUA.as_bytes()
        {
            return Err(ERROR);
        }
        Ok(())
    }
}
