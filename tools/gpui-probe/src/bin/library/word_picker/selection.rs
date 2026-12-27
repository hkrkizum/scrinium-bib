//! Translate public Word records to verified library rows and back.
#[cfg(any(test, all(windows, target_arch = "x86_64", feature = "word")))]
use super::{Mode, Path, SqliteStore, verify};
use super::{Options, Reference};
#[cfg(any(test, all(windows, target_arch = "x86_64", feature = "word")))]
use reference_word::protocol::{Choice, Cluster, Work};

#[derive(Default)]
pub(crate) struct Selection {
    pub(crate) works: Vec<Reference>,
    pub(crate) options: Options,
}

#[cfg(any(test, all(windows, target_arch = "x86_64", feature = "word")))]
impl Selection {
    /// Read every existing source in field order. A changed source must be
    /// corrected separately before this citation can be edited.
    pub(crate) fn existing(path: &Path, library: &str, citation: &Cluster) -> Option<Self> {
        citation.validate().ok()?;
        let ids = citation
            .works
            .iter()
            .map(|work| work.record().reference_id)
            .collect::<Vec<_>>();
        let works = SqliteStore::read_selection(path, &ids).ok()?;
        let selected = Self {
            works,
            options: citation.options.clone(),
        };
        (selected.export(library).as_ref() == Some(&citation.works)).then_some(selected)
    }

    fn export(&self, library: &str) -> Option<Vec<Work>> {
        self.works
            .iter()
            .map(|work| Work::new(library, work).ok())
            .collect()
    }

    /// Revalidate just the retained and newly added entries at submission.
    pub(crate) fn choice(&self, path: &Path, library: &str, mode: Mode) -> Choice {
        if !verify(path, &self.works) {
            return Choice::Unavailable;
        }
        let Some(mut works) = self.export(library) else {
            return Choice::Unavailable;
        };
        match mode {
            Mode::Correct if works.len() == 1 && self.options == Options::default() => works
                .pop()
                .map(Choice::Selected)
                .unwrap_or(Choice::Unavailable),
            Mode::Insert | Mode::Edit => {
                let cluster = Cluster {
                    works,
                    options: self.options.clone(),
                };
                if cluster.validate().is_ok() {
                    Choice::Cite(cluster)
                } else {
                    Choice::Unavailable
                }
            }
            _ => Choice::Unavailable,
        }
    }
}
