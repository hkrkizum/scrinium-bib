//! A copied database can keep its identity. Also pin the original paths.
use std::path::{Path, PathBuf};

pub(crate) type Binding = (PathBuf, PathBuf, String);

pub(crate) fn verified(
    binding: &Binding,
    current: &Path,
    stored: Option<&str>,
    previous: Option<&Binding>,
) -> bool {
    binding.0 == current
        && stored == Some(binding.2.as_str())
        && previous.is_none_or(|original| original == binding)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picker_rejects_moved_exe_restored_database_or_switched_binding() {
        let opened = (
            PathBuf::from("scrinium.exe"),
            PathBuf::from("a.db"),
            "first".to_owned(),
        );
        assert!(verified(&opened, &opened.0, Some("first"), None));
        assert!(!verified(
            &opened,
            Path::new("other.exe"),
            Some("first"),
            None
        ));
        assert!(!verified(&opened, &opened.0, None, None));
        assert!(!verified(
            &opened,
            &opened.0,
            Some("replacement"),
            Some(&opened)
        ));
        let mut changed = opened.clone();
        changed.1 = PathBuf::from("b.db");
        assert!(!verified(
            &changed,
            &changed.0,
            Some("first"),
            Some(&opened)
        ));
        assert!(verified(&opened, &opened.0, Some("first"), Some(&opened)));
    }
}
