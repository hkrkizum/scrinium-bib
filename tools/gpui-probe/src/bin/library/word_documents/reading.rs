//! Assemble visible content and navigation from the same CSL result as the export.
use super::label;
use reference_domain::ReferenceId;
use reference_word_docx::{Rendered, Run, draft};
use std::{collections::HashMap, ops::Range, sync::Arc};

#[derive(Default, Clone, PartialEq, Eq)]
pub(crate) struct Body {
    pub(crate) paragraphs: Vec<Paragraph>,
}

#[derive(Default, Clone, PartialEq, Eq)]
pub(crate) struct Paragraph {
    pub(crate) text: String,
    pub(crate) spans: Vec<Span>,
}

#[derive(Default, Clone, PartialEq, Eq)]
pub(crate) struct Span {
    pub(crate) range: Range<usize>,
    pub(crate) site: Option<usize>,
    pub(crate) error: bool,
    pub(crate) bold: bool,
    pub(crate) italic: bool,
    pub(crate) superscript: bool,
    pub(crate) subscript: bool,
}

pub(crate) struct Reading {
    pub(crate) body: Arc<Body>,
    pub(crate) bibliography: Arc<Body>,
    pub(crate) sites: Vec<Vec<(String, ReferenceId)>>,
    pub(crate) issues: Vec<(usize, String)>,
}

impl Reading {
    pub(super) fn new(
        paragraphs: Vec<draft::Paragraph>,
        sites: &[draft::Site],
        keys: &HashMap<&str, ReferenceId>,
        rendered: Option<&Rendered>,
    ) -> Self {
        let sites = sites
            .iter()
            .map(|site| {
                site.keys
                    .iter()
                    .map(|k| keys.get(k.as_str()).map(|id| (k.clone(), *id)))
                    .collect::<Option<Vec<_>>>()
                    .unwrap_or_default()
            })
            .collect::<Vec<_>>();
        let known = sites.iter().map(|s| !s.is_empty()).collect::<Vec<_>>();
        let mut issues = vec![];
        let paragraphs = paragraphs
            .into_iter()
            .enumerate()
            .map(|(n, p)| {
                let (p, errors) = inline(p, rendered, &known);
                issues.extend(errors.into_iter().map(|e| (n, e)));
                p
            })
            .collect();
        let bibliography = rendered
            .into_iter()
            .flat_map(|r| &r.bibliography)
            .map(|runs| {
                let mut line = Paragraph::default();
                line.append(runs, None);
                line
            })
            .collect();
        Self {
            body: Arc::new(Body { paragraphs }),
            bibliography: Arc::new(Body {
                paragraphs: bibliography,
            }),
            sites,
            issues,
        }
    }
}

impl Paragraph {
    fn append(&mut self, runs: &[Run], site: Option<usize>) {
        for run in runs.iter().filter(|r| !r.text.is_empty()) {
            let start = self.text.len();
            self.text.push_str(&run.text);
            self.spans.push(Span {
                range: start..self.text.len(),
                site,
                error: false,
                bold: run.bold,
                italic: run.italic,
                superscript: run.superscript,
                subscript: run.subscript,
            });
        }
    }
}

fn inline(
    p: draft::Paragraph,
    rendered: Option<&Rendered>,
    known: &[bool],
) -> (Paragraph, Vec<String>) {
    if p.sites.is_empty() && p.issues.is_empty() {
        return (
            Paragraph {
                text: p.text,
                ..Paragraph::default()
            },
            Vec::new(),
        );
    }
    let mut out = Paragraph::default();
    let mut errors = vec![];
    let mut marks = p
        .sites
        .into_iter()
        .map(|(range, i)| (range, Some(i)))
        .collect::<Vec<_>>();
    marks.extend(p.issues.into_iter().map(|range| (range, None)));
    marks.sort_unstable_by_key(|(r, _)| r.start);
    let mut cursor = 0;
    for (range, index) in marks {
        out.text.push_str(&p.text[cursor..range.start]);
        let site = index.filter(|&i| known.get(i) == Some(&true));
        if let Some(runs) = site.and_then(|i| rendered?.citations.get(i)) {
            out.append(runs, site);
        } else {
            let text = &p.text[range.clone()];
            if site.is_none() {
                let why = label(if index.is_some() {
                    "unknown"
                } else {
                    "marker-error"
                });
                errors.push(format!("{why}  {text}"));
            }
            let start = out.text.len();
            out.text.push_str(text);
            out.spans.push(Span {
                range: start..out.text.len(),
                site,
                error: site.is_none(),
                ..Span::default()
            });
        }
        cursor = range.end;
    }
    out.text.push_str(&p.text[cursor..]);
    (out, errors)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_replacements_keep_utf8_boundaries_and_separate_author_styles() {
        let p = draft::Paragraph {
            text: "\u{65e5}[@A] + [@A]".into(),
            sites: vec![(3..7, 0), (10..14, 1)],
            issues: vec![],
        };
        let runs = vec![
            Run {
                text: "\u{6c0f}".into(),
                italic: true,
                ..Run::default()
            },
            Run {
                text: "1".into(),
                superscript: true,
                ..Run::default()
            },
        ];
        let r = Rendered {
            citations: vec![runs.clone(), runs],
            ..Rendered::default()
        };
        let (out, issues) = inline(p, Some(&r), &[true, true]);
        assert_eq!(out.text, "\u{65e5}\u{6c0f}1 + \u{6c0f}1");
        assert!(issues.is_empty());
        assert_eq!(out.spans.len(), 4);
        assert_eq!(out.spans[2].site, Some(1));
        assert!(out.spans[2].italic && out.spans[3].superscript);
        assert_eq!(out.spans[3].range, 13..14);
    }

    #[test]
    fn invalid_and_unknown_markers_keep_literal_text_and_no_partial_numbering() {
        let p = draft::Paragraph {
            text: "[@A] [@?] [@B]".into(),
            sites: vec![(0..4, 0), (10..14, 1)],
            issues: std::iter::once(5..9).collect(),
        };
        let (out, issues) = inline(p, None, &[true, false]);
        assert_eq!(out.text, "[@A] [@?] [@B]");
        assert_eq!(issues.len(), 2);
        assert_eq!(out.spans[0].site, Some(0));
        assert!(out.spans[1..].iter().all(|s| s.error && s.site.is_none()));
    }
}
