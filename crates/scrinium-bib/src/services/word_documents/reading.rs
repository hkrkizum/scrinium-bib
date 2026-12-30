//! Assemble visible content and navigation from the same CSL result as the export.
use super::label;
use reference_domain::ReferenceId;
use reference_word_docx::{Rendered, Run, draft};
use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    ops::Range,
    sync::Arc,
};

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

/// Keys refer to unformatted draft sites. Locations are in the visible body.
pub(crate) type Positions = HashMap<String, Vec<(usize, Range<usize>)>>;

pub(crate) struct Reading {
    pub(crate) positions: Positions,
    // UI-only edit tracking. Renumbering an unchanged citation is not a text edit.
    pub(crate) source: Arc<[u64]>,
    pub(crate) body: Arc<Body>,
    pub(crate) bibliography: Arc<Body>,
    pub(crate) sites: Vec<Vec<(String, ReferenceId)>>,
    pub(crate) issues: Vec<(usize, Range<usize>, String)>,
}

impl Reading {
    pub(super) fn new(
        paragraphs: Vec<draft::Paragraph>,
        sites: &[draft::Site],
        keys: &HashMap<&str, ReferenceId>,
        rendered: Option<&Rendered>,
    ) -> Self {
        let resolved = sites
            .iter()
            .map(|site| {
                site.keys
                    .iter()
                    .filter_map(|k| keys.get(k.as_str()).map(|id| (k.clone(), *id)))
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        let known = resolved
            .iter()
            .zip(sites)
            .map(|(s, site)| !s.is_empty() && s.len() == site.keys.len())
            .collect::<Vec<_>>();
        let mut issues = vec![];
        let mut source = Vec::with_capacity(paragraphs.len());
        let mut positions = Positions::new();
        let paragraphs = paragraphs
            .into_iter()
            .enumerate()
            .map(|(n, p)| {
                let mut hash = DefaultHasher::new();
                p.text.hash(&mut hash);
                source.push(hash.finish());
                let (p, errors) = inline(p, rendered, &known, |i, range| {
                    if let Some(group) = sites.get(i) {
                        for key in &group.keys {
                            positions
                                .entry(key.clone())
                                .or_default()
                                .push((n, range.clone()));
                        }
                    }
                });
                issues.extend(errors.into_iter().map(|(r, e)| (n, r, e)));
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
            positions,
            source: source.into(),
            sites: resolved,
            issues,
        }
    }
}

impl AsRef<str> for Paragraph {
    fn as_ref(&self) -> &str {
        &self.text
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
    mut record: impl FnMut(usize, Range<usize>),
) -> (Paragraph, Vec<(Range<usize>, String)>) {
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
        let before = out.text.len();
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
                errors.push((before..before + text.len(), format!("{why}  {text}")));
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
        if let Some(id) = index {
            record(id, before..out.text.len());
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
    fn index_maps_merged_citation_runs_and_partial_groups_without_authorizing_unknown_clicks() {
        let origin = draft::Paragraph {
            text: "[@A] [@A; @B]".into(),
            sites: vec![(0..4, 0), (5..13, 1)],
            ..Default::default()
        };
        let sites = [
            draft::Site {
                text: "[@A]".into(),
                keys: vec!["A".into()],
                page: None,
                modifiers: Default::default(),
            },
            draft::Site {
                text: "[@A; @B]".into(),
                keys: vec!["A".into(), "B".into()],
                page: None,
                modifiers: Default::default(),
            },
        ];
        let ids = HashMap::from([("A", ReferenceId(1)), ("B", ReferenceId(2))]);
        let r = Rendered {
            citations: vec![
                vec![
                    Run {
                        text: "A".into(),
                        ..Default::default()
                    },
                    Run {
                        text: "1".into(),
                        ..Default::default()
                    },
                ],
                vec![Run {
                    text: "(1, 2)".into(),
                    ..Default::default()
                }],
            ],
            ..Rendered::default()
        };
        let full = Reading::new(vec![origin.clone()], &sites, &ids, Some(&r));
        assert_eq!(full.positions["A"], [(0, 0..2), (0, 3..9)]);
        assert_eq!(full.positions["B"], [(0, 3..9)]);
        let missing = Reading::new(
            vec![origin],
            &sites,
            &HashMap::from([("A", ReferenceId(1))]),
            None,
        );
        assert_eq!(missing.positions["A"], [(0, 0..4), (0, 5..13)]);
        assert_eq!(missing.sites[1], [("A".to_string(), ReferenceId(1))]);
        assert!(missing.body.paragraphs[0].spans.iter().any(|s| s.error));
        assert_eq!(full.source, missing.source);
    }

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
        let (out, issues) = inline(p, Some(&r), &[true], |_, _| {});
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
            |_, _| {},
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
        let (out, issues) = inline(p, Some(&r), &[true, true], |_, _| {});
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
        let (out, issues) = inline(p, None, &[true, false], |_, _| {});
        assert_eq!(out.text, "[@A] [@?] [@B]");
        assert_eq!(issues.len(), 2);
        assert_eq!(issues[0].0, 5..9);
        assert_eq!(issues[1].0, 10..14);
        assert_eq!(out.spans[0].site, Some(0));
        assert!(out.spans[1..].iter().all(|s| s.error && s.site.is_none()));
    }
}
