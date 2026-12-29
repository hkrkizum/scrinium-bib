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
    // Keep direct Word formatting on either side of a marker. Its rendered
    // replacement uses CSL exclusively, even when it spans several Word runs.
    fn prose(
        &mut self,
        text: &str,
        styles: &[(Range<usize>, draft::Emphasis)],
        source: Range<usize>,
    ) {
        if source.is_empty() {
            return;
        }
        let base = self.text.len();
        self.text.push_str(&text[source.clone()]);
        let first = styles.partition_point(|(r, _)| r.end <= source.start);
        for (r, style) in styles[first..]
            .iter()
            .take_while(|(r, _)| r.start < source.end)
        {
            let start = base + r.start.saturating_sub(source.start);
            let end = base + (r.end.min(source.end) - source.start);
            self.spans.push(Span {
                range: start..end,
                bold: style.bold,
                italic: style.italic,
                superscript: style.superscript,
                subscript: style.subscript,
                ..Span::default()
            });
        }
    }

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
    if p.sites.is_empty() && p.issues.is_empty() && p.styles.is_empty() {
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
        out.prose(&p.text, &p.styles, cursor..range.start);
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
    out.prose(&p.text, &p.styles, cursor..p.text.len());
    (out, errors)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserve_surrounding_word_styles_and_let_csl_format_the_replacement() {
        let bold = draft::Emphasis {
            bold: true,
            ..Default::default()
        };
        let sub = draft::Emphasis {
            subscript: true,
            ..Default::default()
        };
        let p = draft::Paragraph {
            text: "\u{65e5}[@A] H2O".into(),
            sites: vec![(3..7, 0)],
            styles: vec![(0..9, bold), (9..10, sub)],
            ..Default::default()
        };
        let r = Rendered {
            citations: vec![vec![Run {
                text: "1".into(),
                superscript: true,
                ..Run::default()
            }]],
            ..Rendered::default()
        };
        let (out, issues) = inline(p, Some(&r), &[true]);
        assert_eq!(out.text, "\u{65e5}1 H2O");
        assert!(issues.is_empty());
        assert_eq!(out.spans.len(), 4);
        assert!(out.spans[0].bold && out.spans[0].site.is_none());
        assert_eq!(out.spans[0].range, 0..3);
        assert_eq!(out.spans[1].site, Some(0));
        assert!(!out.spans[1].bold && out.spans[1].superscript);
        assert!(out.spans[2].bold);
        assert_eq!(out.spans[2].range, 4..6);
        assert!(out.spans[3].subscript);
        assert_eq!(out.spans[3].range, 6..7);
        let (plain, _) = inline(
            draft::Paragraph {
                text: "word".into(),
                styles: vec![(0..4, bold)],
                ..Default::default()
            },
            None,
            &[],
        );
        assert_eq!(plain.spans.len(), 1);
        assert!(plain.spans[0].bold);
    }

    #[test]
    fn inline_replacements_keep_utf8_boundaries_and_separate_author_styles() {
        let p = draft::Paragraph {
            text: "\u{65e5}[@A] + [@A]".into(),
            sites: vec![(3..7, 0), (10..14, 1)],
            ..Default::default()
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
            ..Default::default()
        };
        let (out, issues) = inline(p, None, &[true, false]);
        assert_eq!(out.text, "[@A] [@?] [@B]");
        assert_eq!(issues.len(), 2);
        assert_eq!(out.spans[0].site, Some(0));
        assert!(out.spans[1..].iter().all(|s| s.error && s.site.is_none()));
    }
}
