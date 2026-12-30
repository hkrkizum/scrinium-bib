//! Map page-local points and displayed clusters to the formatted body.
use crate::ui::{
    word_documents::reading::Body,
    word_pages::{
        Atlas,
        map::{Run, Sheet},
    },
};
use std::ops::Range;

/// Use half-open rectangles, preferring the last painted cluster at overlaps.
pub(super) fn at(page: &Sheet, x: f32, y: f32) -> Option<usize> {
    if !(0.0..page.width).contains(&x) || !(0.0..page.height).contains(&y) {
        return None;
    }
    page.runs
        .iter()
        .rposition(|r| (r.x..r.x + r.w).contains(&x) && (r.y..r.y + r.h).contains(&y))
}

/// The selection follows logical text order even when dragged backwards.
/// Read only the drawn clusters. Never slice from the first to the last
/// byte of a selection, which can include hidden text between runs.
pub(super) fn copy(atlas: &Atlas, page: usize, from: usize, to: usize) -> Option<String> {
    let runs = atlas
        .pages
        .get(page)?
        .runs
        .get(from.min(to)..=from.max(to))?;
    const MAX_BYTES: usize = 16 * 1024 * 1024;
    let mut output = String::new();
    let mut previous: Option<&Run> = None;
    for run in runs {
        let text = atlas.paragraphs.get(run.paragraph)?;
        let cluster = text.get(run.start..run.end)?;
        if let Some(prev) = previous {
            if prev.paragraph != run.paragraph {
                output.push('\n');
            } else if let Some(gap) = text.get(prev.end..run.start)
                && gap.len() + output.len() <= MAX_BYTES
                && gap.bytes().all(|b| b == b'\n')
            {
                // Preserve explicit breaks but not automatic line wrapping.
                output.push_str(gap);
            }
        }
        // Bound the output even if a worker repeats a large source range.
        if cluster.is_empty() || cluster.len() + output.len() > MAX_BYTES {
            return None;
        }
        output.push_str(cluster);
        previous = Some(run);
    }
    Some(output)
}

/// A cluster must be inside a resolved citation in the same body paragraph.
pub(super) fn site(run: &Run, aligned: &[Option<usize>], body: &Body) -> Option<usize> {
    let n = aligned.get(run.paragraph).copied().flatten()?;
    let paragraph = body.paragraphs.get(n)?;
    paragraph.text.get(run.start..run.end)?;
    let spans = &paragraph.spans;
    let i = spans.partition_point(|span| span.range.end <= run.start);
    let span = spans.get(i)?;
    if span.error
        || run.start >= run.end
        || span.range.start > run.start
        || span.range.end < run.end
    {
        return None;
    }
    span.site
}

/// A paragraph may continue onto later sheets. Stop at the first displayed
/// cluster overlapping this UTF-8 range, regardless of earlier identical text.
pub(super) fn locate(
    atlas: &Atlas,
    aligned: &[Option<usize>],
    paragraph: usize,
    range: Option<&Range<usize>>,
) -> Option<(usize, Run)> {
    let source = aligned.iter().position(|p| *p == Some(paragraph))?;
    if range.is_some_and(Range::is_empty) {
        return None;
    }
    atlas.pages.iter().enumerate().find_map(|(page, sheet)| {
        sheet
            .runs
            .iter()
            .find(|r| {
                r.paragraph == source && range.is_none_or(|v| r.start < v.end && v.start < r.end)
            })
            .map(|r| (page, *r))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::word_documents::reading::{Paragraph, Span};

    #[test]
    fn an_identical_citation_after_a_page_break_goes_to_the_correct_site()
    -> Result<(), &'static str> {
        let first = "\u{8ad6}\u{6587} (1)";
        let doc = wordcraft_doc::Document::from_text(&format!("{first}\u{c}{first}"));
        let layout = wordcraft_layout::layout(&doc, &mut Default::default(), &Default::default());
        let atlas = Atlas::from_layout(&doc, &layout);
        let first_range = first.len() - 3..first.len();
        let second_range = first.len() * 2 - 2..first.len() * 2 + 1;
        let body = Body {
            paragraphs: vec![Paragraph {
                text: format!("{first}\n{first}"),
                spans: vec![
                    Span {
                        range: first_range,
                        site: Some(12),
                        ..Default::default()
                    },
                    Span {
                        range: second_range.clone(),
                        site: Some(27),
                        ..Default::default()
                    },
                ],
            }],
        };
        let aligned = atlas.align(&body.paragraphs);
        let (page, glyph) =
            locate(&atlas, &aligned, 0, Some(&second_range)).ok_or("missing citation")?;
        assert_eq!((page, glyph.start), (1, second_range.start));
        let sheet = &atlas.pages[page];
        let index =
            at(sheet, glyph.x + 0.5 * glyph.w, glyph.y + 0.5 * glyph.h).ok_or("hit failed")?;
        assert_eq!(site(&sheet.runs[index], &aligned, &body), Some(27));
        let (page, start) = locate(&atlas, &aligned, 0, None).ok_or("missing Japanese body")?;
        assert_eq!((page, start.start), (0, 0));
        assert_eq!(site(&start, &aligned, &body), None);
        assert_eq!(
            copy(&atlas, 1, sheet.runs.len() - 1, 0).as_deref(),
            Some(first)
        );
        assert_eq!(copy(&atlas, 0, 0, 0).as_deref(), Some("\u{8ad6}"));
        assert_eq!(site(&glyph, &[None], &body), None);
        assert!(locate(&atlas, &[None], 0, None).is_none());
        assert!(locate(&atlas, &aligned, 0, Some(&(1..1))).is_none());
        assert!(locate(&atlas, &aligned, 1, None).is_none());
        Ok(())
    }

    #[test]
    fn repeated_citations_cross_portrait_and_landscape_sections_without_false_jumps()
    -> Result<(), Box<dyn std::error::Error>> {
        use wordcraft_doc::{Document, Path, StoryRef};

        let first = "\u{8ad6} (1)";
        let mut doc = Document::from_text(&[first; 3].join("\n"));
        let mut landscape = doc.last_section.clone();
        landscape.landscape = true;
        std::mem::swap(&mut landscape.page_w, &mut landscape.page_h);
        doc.para_mut(StoryRef::Body, &Path::top(0))?.section = Some(Box::default());
        doc.para_mut(StoryRef::Body, &Path::top(1))?.section = Some(Box::new(landscape));
        let doc = wordcraft_docx::read(&wordcraft_docx::write(&doc)?)?;
        let layout = wordcraft_layout::layout(&doc, &mut Default::default(), &Default::default());
        let atlas = Atlas::from_layout(&doc, &layout);
        let range = first.len() - 3..first.len();
        let body = Body {
            paragraphs: (0..3)
                .map(|index| Paragraph {
                    text: first.into(),
                    spans: vec![Span {
                        range: range.clone(),
                        site: Some(index),
                        ..Default::default()
                    }],
                })
                .collect(),
        };
        let aligned = atlas.align(&body.paragraphs);
        assert_eq!(atlas.pages.len(), 3);
        for index in 0..3 {
            let (page, glyph) =
                locate(&atlas, &aligned, index, Some(&range)).ok_or("missing target")?;
            assert_eq!(page, index);
            let sheet = &atlas.pages[page];
            assert_eq!(sheet.width > sheet.height, page == 1);
            let k = at(sheet, glyph.x + 0.5 * glyph.w, glyph.y + 0.5 * glyph.h).ok_or("miss")?;
            assert_eq!(site(&sheet.runs[k], &aligned, &body), Some(index));
        }
        Ok(())
    }

    fn piece(paragraph: usize, x: f32, start: usize, end: usize) -> Run {
        Run {
            paragraph,
            start,
            end,
            x,
            y: 20.,
            w: 10.,
            h: 12.,
        }
    }

    #[test]
    fn shared_edges_belong_to_one_cluster_and_blank_space_is_inert() {
        let sheet = Sheet {
            width: 100.,
            height: 100.,
            runs: vec![piece(0, 30., 0, 1), piece(0, 40., 1, 2)],
        };
        assert_eq!(at(&sheet, 30., 20.), Some(0));
        assert_eq!(at(&sheet, 40., 20.), Some(1));
        assert_eq!(at(&sheet, 40., 32.), None);
        assert_eq!(at(&sheet, 50., 31.), None);
        assert_eq!(at(&sheet, f32::NAN, 25.), None);
    }

    #[test]
    fn copying_skips_hidden_bytes_and_keeps_paragraph_boundaries() {
        let mut atlas = Atlas {
            paragraphs: vec!["aSECRETb\nc".into(), "\u{8ad6}".into()],
            pages: vec![Sheet {
                width: 100.,
                height: 100.,
                runs: vec![
                    piece(0, 30., 0, 1),
                    piece(0, 40., 7, 8),
                    piece(0, 50., 9, 10),
                    piece(1, 60., 0, 3),
                ],
            }],
        };
        assert_eq!(copy(&atlas, 0, 0, 3).as_deref(), Some("ab\nc\n\u{8ad6}"));
        assert_eq!(copy(&atlas, 0, 2, 1).as_deref(), Some("b\nc"));
        assert_eq!(copy(&atlas, 1, 0, 1), None);
        assert_eq!(copy(&atlas, 0, usize::MAX, 0), None);
        atlas.pages[0].runs[3].end = 1;
        assert_eq!(copy(&atlas, 0, 0, 3), None);
    }
}
