//! Device-local settings. Keep a malformed or concurrently edited file intact.
use super::{SAVING, config_dir, fs, invalid, io, lock_settings, stage};
use crate::commands::Keymap;
use std::path::Path;

pub(crate) fn load() -> io::Result<Keymap> {
    read(&config_dir())
}

fn read(dir: &Path) -> io::Result<Keymap> {
    let keys: Keymap = super::load(&dir.join("shortcuts.toml"))?;
    keys.validate().map_err(|_| invalid())?;
    Ok(keys)
}

pub(crate) fn save(shown: &Keymap, next: &Keymap) -> io::Result<()> {
    save_in(&config_dir(), shown, next)
}

fn save_in(dir: &Path, shown: &Keymap, next: &Keymap) -> io::Result<()> {
    next.validate().map_err(|_| invalid())?;
    let _guard = SAVING.lock().map_err(|_| invalid())?;
    fs::create_dir_all(dir)?;
    let path = dir.join("shortcuts.toml");
    let _lock = lock_settings(&path)?;
    if read(dir)? != *shown {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    stage(&path, next)?.persist(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn changes_are_local_and_never_clobber_other_edits_or_broken_files()
    -> Result<(), Box<dyn std::error::Error>> {
        let tmp = tempfile::tempdir()?;
        let d = tmp.path();
        let defaults = read(d)?;
        let changed = toml::from_str("[bindings]\npalette='Ctrl+K P'")?;
        save_in(d, &defaults, &changed)?;
        assert_eq!(read(d)?, changed);
        assert!(save_in(d, &defaults, &defaults).is_err());
        assert_eq!(read(d)?, changed);
        let path = d.join("shortcuts.toml");
        for bad in [
            "[bindings]\nunknown='F4'",
            "[bindings]\npalette='Ctrl+K'",
            "[bindings]\nfind='Ctrl+S'",
        ] {
            fs::write(&path, bad)?;
            assert!(read(d).is_err());
            assert!(save_in(d, &changed, &defaults).is_err());
            assert_eq!(fs::read_to_string(&path)?, bad);
        }
        Ok(())
    }
}
