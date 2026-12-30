//! Compare citations at their original paragraph and UTF-8 offset. Never
//! interpret any notation other than the current and requested pair.
use super::{Path, label};
use reference_word_docx::draft::{Draft, Paragraph, Proof, Syntax};
use std::collections::BTreeMap;

pub(super) struct Impact {
    pub(super) proof: Proof,
    pub(super) syntax: Syntax,
    pub(super) rows: Vec<Change>,
}
pub(super) struct Change {
    paragraph: usize,
    column: usize,
    old: Option<String>,
    new: Option<String>,
}
impl Change {
    pub(super) fn description(&self) -> String {
        let absent = label("project-syntax-plain");
        format!(
            "{} {} \u{b7} {}    {}  \u{2192}  {}",
            label("project-syntax-paragraph"),
            self.paragraph,
            self.column,
            self.old.as_deref().unwrap_or(absent),
            self.new.as_deref().unwrap_or(absent)
        )
    }
}

type Mark = (usize, usize, String);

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
                (r.start, text)
            })
            .chain(
                p.issues
                    .iter()
                    .map(|r| (r.start, label("project-syntax-malformed").into())),
            )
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
    let mut positions = BTreeMap::<_, (Option<String>, Option<String>)>::new();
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
        syntax,
        rows: changes(old, new),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn equal_site_counts_can_retarget_a_reference_or_mask_lost_citations() {
        let old = vec![
            (1, 0, "A".to_string()),
            (2, 2, "B".to_string()),
            (3, 5, "A".to_string()),
        ];
        let next = vec![
            (1, 0, "cite:A".to_string()),
            (2, 5, "B".to_string()),
            (3, 5, "A".to_string()),
        ];
        let diff = changes(old, next);
        assert_eq!(diff.len(), 3);
        assert_eq!(
            (&diff[0].old, &diff[0].new),
            (&Some("A".into()), &Some("cite:A".into()))
        );
        assert!(diff[1].new.is_none());
        assert!(diff[2].old.is_none());
        assert!(changes(Vec::new(), Vec::new()).is_empty());
    }
}
