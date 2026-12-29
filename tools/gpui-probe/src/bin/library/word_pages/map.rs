//! Page hit testing in the coordinates used to draw the proof. The UI never
//! parses the manuscript or guesses which copy of a formatted citation was clicked.

mod fonts;
#[cfg(test)]
mod tests;
mod wire;

use crate::word_documents::reading::Body;
use std::collections::HashMap;
use wordcraft_doc::{
    Document, StoryRef,
    para::{COLUMN_BREAK, OBJ, PAGE_BREAK},
};
use wordcraft_layout::{DocLayout, Placed, para::ClKind, turn_point};

const MAX_TEXT: usize = 16 * 1024 * 1024;
const MAX_RUNS: usize = 300_000;
const MAX_PARAGRAPHS: usize = 150_000;
const MAX_PAGES: usize = 50_000;

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Atlas {
    pub(crate) pages: Vec<Sheet>,
    pub(crate) paragraphs: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Sheet {
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(crate) runs: Vec<Run>,
}

/// The visual box of one shaped text cluster, in points. The UTF-8 range
/// is local to the indicated paragraph; a paragraph can span several pages.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Run {
    pub(crate) paragraph: usize,
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) w: f32,
    pub(crate) h: f32,
}

pub(crate) use self::fonts::prepare;

impl Atlas {
    pub(crate) fn from_layout(doc: &Document, layout: &DocLayout) -> Self {
        let mut atlas = Self {
            pages: layout
                .pages
                .iter()
                .map(|page| Sheet {
                    width: page.w,
                    height: page.h,
                    runs: Vec::new(),
                })
                .collect(),
            paragraphs: Vec::new(),
        };
        if atlas.pages.len() > MAX_PAGES {
            return Self::default();
        }
        // Huge documents still get a page proof. Never send an incomplete
        // hit map that could bind a click to another work.
        if !atlas.collect(doc, layout) {
            atlas.paragraphs = Vec::new();
            for sheet in &mut atlas.pages {
                sheet.runs = Vec::new();
            }
        }
        atlas
    }

    fn collect(&mut self, doc: &Document, layout: &DocLayout) -> bool {
        let paths = doc.para_paths(StoryRef::Body);
        if paths.len() > MAX_PARAGRAPHS {
            return false;
        }
        let mut offsets = HashMap::new();
        let mut bytes = 0;
        for path in &paths {
            let Some(p) = doc.para(StoryRef::Body, path) else {
                return false;
            };
            bytes += p.text.len();
            if bytes > MAX_TEXT {
                return false;
            }
            // Inline pictures, notes, bookmarks, etc. occupy one replacement
            // character in WordCraft, and no bytes in the GPUI body.
            let objects: Vec<usize> = p.text.match_indices(OBJ).map(|(i, _)| i).collect();
            let text = p
                .text
                .replace(OBJ, "")
                .replace([COLUMN_BREAK, PAGE_BREAK], "\n");
            offsets.insert(path, (self.paragraphs.len(), objects));
            self.paragraphs.push(text);
        }
        let mut count = 0;
        for (sheet, page) in self.pages.iter_mut().zip(&layout.pages) {
            for item in &page.items {
                let Placed::Lines {
                    story: StoryRef::Body,
                    path,
                    para,
                    l0,
                    l1,
                    x,
                    y,
                    turn,
                } = item
                else {
                    continue;
                };
                let Some(&(paragraph, ref objects)) = offsets.get(path) else {
                    continue;
                };
                let offset = |n: usize| {
                    n.saturating_sub(OBJ.len_utf8() * objects.partition_point(|i| *i < n))
                };
                let Some(lines) = para.lines.get(*l0..*l1) else {
                    continue;
                };
                let Some(first) = lines.first() else { continue };
                for line in lines {
                    for k in line.c0..line.c1 {
                        let Some(c) = para.clusters.get(k) else {
                            continue;
                        };
                        if !matches!(c.kind, ClKind::Text | ClKind::Space | ClKind::Tab) {
                            continue;
                        }
                        let (Some(left), Some(right)) = (line.cl_left(k), line.cl_right(k)) else {
                            continue;
                        };
                        let top = line.top - first.top;
                        let (a, b) = turn_point(*turn, *x, *y, left, top);
                        let (d, e) = turn_point(*turn, *x, *y, right, top + line.height);
                        let run = Run {
                            paragraph,
                            start: offset(c.start),
                            end: offset(c.end),
                            x: a.min(d),
                            y: b.min(e),
                            w: (d - a).abs(),
                            h: (e - b).abs(),
                        };
                        if run.valid(&self.paragraphs) {
                            if count == MAX_RUNS {
                                return false;
                            }
                            sheet.runs.push(run);
                            count += 1;
                        }
                    }
                }
            }
        }
        true
    }

    pub(crate) fn valid(&self) -> bool {
        !self.pages.is_empty()
            && self.pages.len() <= MAX_PAGES
            && self.paragraphs.len() <= MAX_PARAGRAPHS
            && self.paragraphs.iter().map(String::len).sum::<usize>() <= MAX_TEXT
            && self.pages.iter().map(|s| s.runs.len()).sum::<usize>() <= MAX_RUNS
            && self.pages.iter().all(|sheet| {
                [sheet.width, sheet.height]
                    .iter()
                    .all(|side| (1.0..=1_000_000.).contains(side))
                    && sheet.runs.iter().all(|r| r.valid(&self.paragraphs))
            })
    }

    /// Bind only exact UTF-8 projections. The normal path is positional,
    /// including repeated paragraphs, with the generated bibliography after
    /// the body. If the parser inserted or omitted a paragraph, accept only
    /// unambiguous anchors on both sides, in document order.
    pub(crate) fn align(&self, body: &Body) -> Vec<Option<usize>> {
        let lines = &body.paragraphs;
        if self.paragraphs.len() >= lines.len()
            && self
                .paragraphs
                .iter()
                .zip(lines)
                .all(|(left, right)| left == &right.text)
        {
            return (0..self.paragraphs.len())
                .map(|i| (i < lines.len()).then_some(i))
                .collect();
        }
        let mut known = HashMap::new();
        for (i, p) in lines.iter().enumerate() {
            known
                .entry(p.text.as_str())
                .and_modify(|v| *v = None)
                .or_insert(Some(i));
        }
        let mut aligned = vec![None; self.paragraphs.len()];
        let mut seen = HashMap::<&str, usize>::new();
        for (i, p) in self.paragraphs.iter().enumerate() {
            if let Some(&Some(n)) = known.get(p.as_str()) {
                if let Some(&previous) = seen.get(p.as_str()) {
                    aligned[previous] = None;
                } else {
                    seen.insert(p, i);
                    aligned[i] = Some(n);
                }
            }
        }
        if !aligned.iter().flatten().is_sorted() {
            aligned.fill(None);
        }
        aligned
    }
}

impl Run {
    fn valid(&self, paragraphs: &[String]) -> bool {
        self.start < self.end
            && paragraphs
                .get(self.paragraph)
                .is_some_and(|p| p.get(self.start..self.end).is_some())
            && self.w > 0.
            && self.h > 0.
            && [self.x, self.y, self.w, self.h]
                .iter()
                .all(|n| n.abs() <= 1_000_000.)
    }
}
