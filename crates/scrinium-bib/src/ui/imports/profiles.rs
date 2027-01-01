//! A profile supplies reusable import options, never a source file or decisions.

use std::path::PathBuf;

use gpui::{App, Context, Window};

use super::{ImportView, source_id};
use crate::services::operations::presets::{Collection, PROFILES, fields, profile};
use crate::ui::{
    config::ImportProfile,
    presets::{Owner, Presets},
};

fn root_ready(pending: bool, path: &str) -> bool {
    !pending || path.trim().is_empty()
}

impl ImportView {
    pub(super) fn needs_root_review(&self, cx: &App) -> bool {
        !root_ready(self.review_root, &self.root.read(cx).value())
    }
}

impl Owner for ImportView {
    type Value = ImportProfile;
    const TITLE: &'static str = "profile-title";

    const COLLECTION: Collection<ImportProfile> = PROFILES;

    fn presets(&mut self) -> &mut Presets<ImportProfile> {
        &mut self.profiles
    }

    fn current(&self, cx: &App) -> Result<ImportProfile, &'static str> {
        let file = PathBuf::from(self.file.read(cx).value().trim());
        let source = source_id(&file, &self.source.read(cx).value());
        profile(self.format, &source, &self.root.read(cx).value())
    }

    fn restore(
        &mut self,
        value: ImportProfile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), &'static str> {
        let (format, root) = fields(&value)?;
        self.format = format;
        self.review_root = !root.is_empty();
        self.root
            .update(cx, |state, cx| state.set_value(root.to_owned(), window, cx));
        self.source
            .update(cx, |state, cx| state.set_value(value.source, window, cx));
        self.history.clear();
        self.message = "";
        cx.notify();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::FORMATS;
    use super::*;
    use crate::services::imports::Format;

    #[test]
    fn stored_profiles_round_trip_all_formats_and_require_root_review()
    -> Result<(), Box<dyn std::error::Error>> {
        let temp = tempfile::tempdir()?;
        let db = temp.path().join("library.sqlite3");
        let root = temp.path().join("original pdfs");
        for (name, format) in FORMATS {
            let value = profile(format, " study ", root.to_str().ok_or("path")?)?;
            assert_eq!(value.source, "study");
            assert_eq!(value.root, root);
            crate::config::update_library(&db, |c| {
                c.profiles.insert(name.into(), value.clone());
                Ok(())
            })?;
            let loaded = crate::config::library(&db)?
                .profiles
                .remove(name)
                .ok_or("profile")?;
            assert_eq!(loaded, value);
            let (restored, path) = fields(&loaded)?;
            assert_eq!(restored, format);
            assert!(!root_ready(true, path));
            assert!(root_ready(false, path));
            assert!(root_ready(true, ""));
        }
        Ok(())
    }

    #[test]
    fn invalid_profile_fields_cannot_redirect_a_preview() -> Result<(), &'static str> {
        assert!(profile(Format::Nbib, "  ", "").is_err());
        assert!(profile(Format::Nbib, "study", "../data").is_err());
        assert!(profile(Format::Nbib, "study", "//server/share").is_err());
        #[cfg(unix)]
        assert!(profile(Format::Nbib, "study", r"C:\other\drive").is_err());
        assert!(profile(Format::Nbib, "bad\nname", "").is_err());
        let mut value = profile(Format::Ris, "study", "")?;
        value.format = "unknown".into();
        assert!(fields(&value).is_err());
        Ok(())
    }
}
