//! Per-manuscript reading position. No path, text or citation is stored.

use crate::config;
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// Page magnification remembered independently of the viewport size.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Zoom {
    /// Fit the page width to the available space.
    #[default]
    Width,
    /// Fit the entire page to the available space.
    Whole,
    /// Use the specified zoom percentage.
    Percent(u16),
}

/// A manuscript's view preferences. Invalid values cannot overwrite valid settings.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Saved {
    /// Zero-based page number.
    pub page: usize,
    /// Reading position within the page, from zero through one.
    pub fraction: f32,
    /// Page magnification.
    pub zoom: Zoom,
    /// Text preview magnification in percent.
    pub text_scale: u16,
}

fn file_for(root: &Path, path: &Path) -> PathBuf {
    // Use the filename as registered, independent of whether Word has
    // temporarily renamed the original while replacing it on save.
    let key: String = Sha256::digest(path.as_os_str().as_encoded_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    root.join("word-preview").join(format!("{key}.json"))
}

impl Saved {
    /// Treat an unreadable or out-of-range position as a first visit.
    pub fn read(path: &Path) -> Option<Self> {
        path.file_name()?;
        Self::read_file(&file_for(&config::config_dir(), path))
    }

    /// Persist only the view in the profile. The manuscript is never opened.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
        self.save_file(&file_for(&config::config_dir(), path))
    }

    fn valid(&self) -> bool {
        self.page < 50_000
            && (0.0..=1.0).contains(&self.fraction)
            && (50..=300).contains(&self.text_scale)
            && matches!(
                self.zoom,
                Zoom::Width | Zoom::Whole | Zoom::Percent(25..=400)
            )
    }

    fn read_file(file: &Path) -> Option<Self> {
        let json = config::legacy_text(file, 1024).ok()??;
        let view: Self = serde_json::from_str(&json).ok()?;
        view.valid().then_some(view)
    }

    fn save_file(&self, file: &Path) -> io::Result<()> {
        if !self.valid() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let parent = file.parent().ok_or(io::ErrorKind::InvalidInput)?;
        fs::create_dir_all(parent)?;
        let mut temp = tempfile::NamedTempFile::new_in(parent)?;
        serde_json::to_writer(&mut temp, self)?;
        temp.persist(file).map_err(|e| e.error)?;
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    const FIRST: Saved = Saved {
        page: 0,
        fraction: 0.,
        zoom: Zoom::Width,
        text_scale: 100,
    };

    #[test]
    fn same_name_in_another_folder_has_independent_anonymous_state() -> std::io::Result<()> {
        let root = tempfile::tempdir()?;
        let a = file_for(root.path(), Path::new("private/draft.docx"));
        let b = file_for(root.path(), Path::new("public/draft.docx"));
        assert_ne!(a, b);
        assert!(Saved::read_file(&a).is_none());
        FIRST.save_file(&a)?;
        assert!(Saved::read_file(&b).is_none());
        for zoom in [Zoom::Whole, Zoom::Percent(25), Zoom::Percent(400)] {
            let last = Saved {
                page: 49_999,
                fraction: 1.,
                zoom,
                text_scale: 300,
            };
            last.save_file(&a)?;
            assert_eq!(Saved::read_file(&a), Some(last));
        }
        let parent = a.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
        assert_eq!(std::fs::read_dir(parent)?.count(), 1);
        let filename = a.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
        assert_eq!(filename.len(), 64);
        assert!(filename.bytes().all(|b| b.is_ascii_hexdigit()));
        let content = std::fs::read_to_string(&a)?;
        assert!(!content.contains("private") && !content.contains("draft"));
        Ok(())
    }

    #[test]
    fn invalid_state_never_overwrites_the_last_good_position() -> std::io::Result<()> {
        let root = tempfile::tempdir()?;
        let file = root.path().join("view.json");
        FIRST.save_file(&file)?;
        for invalid in [
            Saved {
                page: 50_000,
                ..FIRST
            },
            Saved {
                fraction: f32::NAN,
                ..FIRST
            },
            Saved {
                fraction: -0.01,
                ..FIRST
            },
            Saved {
                fraction: 1.01,
                ..FIRST
            },
            Saved {
                zoom: Zoom::Percent(24),
                ..FIRST
            },
            Saved {
                zoom: Zoom::Percent(401),
                ..FIRST
            },
            Saved {
                text_scale: 49,
                ..FIRST
            },
            Saved {
                text_scale: 301,
                ..FIRST
            },
        ] {
            assert!(invalid.save_file(&file).is_err());
            assert_eq!(Saved::read_file(&file), Some(FIRST));
        }
        Ok(())
    }

    #[test]
    fn malformed_or_oversized_settings_do_not_block_opening_the_document() -> std::io::Result<()> {
        let root = tempfile::tempdir()?;
        let file = root.path().join("view.json");
        let valid = serde_json::to_string(&FIRST)?;
        for bad in [
            "{".to_owned(),
            valid.replace("100", "0"),
            valid.replace("Width", "Invalid"),
            format!("{valid}{}", " ".repeat(2048)),
        ] {
            std::fs::write(&file, bad)?;
            assert!(Saved::read_file(&file).is_none());
        }
        assert!(Saved::read_file(root.path()).is_none());
        FIRST.save_file(&file)?;
        assert_eq!(Saved::read_file(&file), Some(FIRST));
        Ok(())
    }
}
