//! Compare citations at their original paragraph and UTF-8 offset. Never
//! interpret any notation other than the current and requested pair.
use reference_word_docx::draft::{Draft, Paragraph, Proof, Syntax};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// A review that can authorize exactly the comparison that produced it.
pub struct Impact {
    proof: Proof,
    path: PathBuf,
    original: Syntax,
    syntax: Syntax,
    /// Ordered changes by paragraph and character column.
    pub rows: Vec<Change>,
}
impl Impact {
    pub(super) fn applies_to(&self, path: &Path, original: &Syntax, syntax: &Syntax) -> bool {
        self.path == path && self.original == *original && self.syntax == *syntax
    }

    pub(super) fn verify(&self) -> Result<(), &'static str> {
        self.proof
            .check_current()
            .map_err(|_| "project-syntax-stale")
    }
}

/// The meaning of one marker. A malformed marker cannot equal a translated label.
#[derive(Debug, PartialEq, Eq)]
pub enum Meaning {
    /// Citation keys with their locators.
    Citation(String),
    /// Unreadable marker in the selected notation.
    Malformed,
}

/// Before and after interpretation at one character position.
pub struct Change {
    /// One-based paragraph number.
    pub paragraph: usize,
    /// One-based character column.
    pub column: usize,
    /// Previous marker, or ordinary text.
    pub old: Option<Meaning>,
    /// Proposed marker, or ordinary text.
    pub new: Option<Meaning>,
}

type Mark = (usize, usize, Meaning);

fn marks(draft: &Draft, paragraphs: &[Paragraph]) -> Vec<Mark> {
    let mut result = Vec::new();
    for (i, p) in paragraphs.iter().enumerate() {
        let mut positions = p
            .sites
            .iter()
            .map(|(r, n)| {
                let site = &draft.sites()[*n];
                let mut text = if let Some(pages) = draft.group_pages(*n) {
                    site.keys
                        .iter()
                        .zip(pages)
                        .map(|(key, page)| format!("{key}, {page}"))
                        .collect::<Vec<_>>()
                        .join("; ")
                } else {
                    site.keys.join("; ")
                };
                if let Some(page) = &site.page {
                    text.push_str(", ");
                    text.push_str(page);
                }
                (r.start, Meaning::Citation(text))
            })
            .chain(p.issues.iter().map(|r| (r.start, Meaning::Malformed)))
            .collect::<Vec<_>>();
        positions.sort_unstable_by_key(|item| item.0);
        let (mut last, mut column) = (0, 1);
        for (offset, text) in positions {
            column += p.text[last..offset].chars().count();
            last = offset;
            result.push((i + 1, column, text));
        }
    }
    result
}

fn changes(old: Vec<Mark>, new: Vec<Mark>) -> Vec<Change> {
    let mut positions = BTreeMap::<_, (Option<Meaning>, Option<Meaning>)>::new();
    for (p, c, text) in old {
        positions.entry((p, c)).or_default().0 = Some(text);
    }
    for (p, c, text) in new {
        positions.entry((p, c)).or_default().1 = Some(text);
    }
    positions
        .into_iter()
        .filter(|(_, (a, b))| a != b)
        .map(|((paragraph, column), (old, new))| Change {
            paragraph,
            column,
            old,
            new,
        })
        .collect()
}

pub(super) fn compare(
    path: &Path,
    current: &Syntax,
    syntax: Syntax,
) -> Result<Impact, &'static str> {
    let scan = |syntax: &Syntax| {
        let (draft, p) =
            Draft::preview_with(path, syntax).map_err(|_| "project-syntax-unreadable")?;
        Ok::<_, &'static str>((marks(&draft, &p), draft.proof()))
    };
    let (old, original) = scan(current)?;
    let (new, proof) = scan(&syntax)?;
    original
        .check_current()
        .map_err(|_| "project-syntax-stale")?;
    proof.check_current().map_err(|_| "project-syntax-stale")?;
    Ok(Impact {
        proof,
        path: path.to_owned(),
        original: current.clone(),
        syntax,
        rows: changes(old, new),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn equal_site_counts_can_retarget_a_reference_or_mask_lost_citations() {
        let citation = |s: &str| Meaning::Citation(s.to_owned());
        let old = vec![
            (1, 0, citation("A")),
            (2, 2, citation("B")),
            (3, 5, citation("A")),
        ];
        let next = vec![
            (1, 0, citation("cite:A")),
            (2, 5, citation("B")),
            (3, 5, citation("A")),
        ];
        let diff = changes(old, next);
        assert_eq!(diff.len(), 3);
        assert_eq!(
            (&diff[0].old, &diff[0].new),
            (&Some(citation("A")), &Some(citation("cite:A")))
        );
        assert!(diff[1].new.is_none());
        assert!(diff[2].old.is_none());
        assert!(changes(Vec::new(), Vec::new()).is_empty());
    }
}
