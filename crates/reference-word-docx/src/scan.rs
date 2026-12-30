//! Map markers in decoded text to their XML fragments and visible preview ranges.
//! Each format supplies its own rules for crossing the selected fragments.
use crate::{
    model::{Error, Result},
    syntax::{MAX_MARKER_BYTES, Site, Syntax},
};
use roxmltree::Node;
use std::ops::Range;

const BAD: Error = Error::Unsupported;
const MAX_SITES: usize = 10_000;

/// Explicit run properties supported by the text-only reading view.
/// Full font and style inheritance belong to the page renderer.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Emphasis {
    /// Bold glyphs.
    pub bold: bool,
    /// Italic glyphs.
    pub italic: bool,
    /// Raised text.
    pub superscript: bool,
    /// Lowered text.
    pub subscript: bool,
}

/// One visible body paragraph, including those in tables. Ranges are UTF-8
/// byte offsets into this paragraph, not into the underlying XML or its runs.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Paragraph {
    /// Decoded prose and unformatted markers, with hard breaks and tabs.
    pub text: String,
    /// Ordered, nonoverlapping direct formatting in visible text coordinates.
    pub styles: Vec<(Range<usize>, Emphasis)>,
    /// Each marker range and its zero-based index in the draft's site list.
    pub sites: Vec<(Range<usize>, usize)>,
    /// Unsupported or malformed marker ranges. No partial rendering is final.
    pub issues: Vec<Range<usize>>,
}

#[derive(Default)]
pub(crate) struct Scan {
    pub(crate) sites: Vec<Site>,
    pub(crate) group_pages: std::collections::BTreeMap<usize, Vec<String>>,
    pub(crate) cuts: Vec<Cut>,
    pub(crate) issues: usize,
    pub(crate) concealed: bool,
}

// Each cut touches exactly one source text fragment. Only the first cut of a
// fragmented marker receives the field. Other cuts remove continuation text.
pub(crate) struct Cut {
    pub(crate) element: usize,
    pub(crate) local: Range<usize>,
    pub(crate) insert: Option<usize>,
}

pub(crate) struct Chunk<'a> {
    pub(crate) element: Node<'a, 'a>,
    range: Range<usize>,
    visible_offset: Option<usize>,
}

#[derive(Default)]
pub(crate) struct Line<'a> {
    raw: String,
    chunks: Vec<Chunk<'a>>,
    pub(crate) visible: Option<Paragraph>,
}

impl<'a> Line<'a> {
    pub(crate) fn append(&mut self, node: Node<'a, 'a>, visible: bool, style: Emphasis) {
        let start = self.raw.len();
        for child in node.children().filter(|c| c.is_text()) {
            self.raw.push_str(child.text().unwrap_or_default());
        }
        self.record(node, visible, style, start);
    }

    pub(crate) fn fragment(&mut self, node: Node<'a, 'a>, text: &str, style: Emphasis) {
        let start = self.raw.len();
        self.raw.push_str(text);
        self.record(node, true, style, start);
    }

    fn record(&mut self, node: Node<'a, 'a>, visible: bool, style: Emphasis, start: usize) {
        let visible_offset = visible.then(|| {
            if let Some(p) = &mut self.visible {
                let offset = p.text.len();
                p.text.push_str(&self.raw[start..]);
                if offset != p.text.len() && style != Emphasis::default() {
                    if let Some((last, previous)) = p.styles.last_mut()
                        && *previous == style
                        && last.end == offset
                    {
                        last.end = p.text.len();
                    } else {
                        p.styles.push((offset..p.text.len(), style));
                    }
                }
                offset
            } else {
                start
            }
        });
        self.chunks.push(Chunk {
            element: node,
            range: start..self.raw.len(),
            visible_offset,
        });
    }

    pub(crate) fn finish(
        &mut self,
        check_range: impl Fn(&[Chunk<'_>]) -> Result<()>,
        syntax: &Syntax,
        scan: &mut Scan,
        preview: Option<&mut Vec<Paragraph>>,
        main: bool,
    ) -> Result<()> {
        let (open, close) = syntax.delimiters();
        // Suppressing a private run inside a delimiter can manufacture a
        // visible opener that the raw scan cannot see. Use the same check
        // in strict mode, where no preview paragraph is retained.
        if self.chunks.iter().any(|c| c.visible_offset.is_none()) {
            let visible = self
                .chunks
                .iter()
                .filter(|c| c.visible_offset.is_some())
                .map(|c| &self.raw[c.range.clone()])
                .collect::<String>();
            if visible.matches(open).count() != self.raw.matches(open).count() {
                return Err(BAD);
            }
        }
        let mut offset = 0;
        while let Some(index) = self.raw[offset..].find(open) {
            if !main {
                return Err(BAD);
            }
            let start = offset + index;
            // A new opening delimiter before the closer restarts parsing.
            // Stop at the first boundary to keep malformed inputs linear.
            let after_open = start + open.len();
            let tail = &self.raw[after_open..];
            let boundary = tail
                .char_indices()
                .take_while(|&(i, _)| i <= MAX_MARKER_BYTES)
                .find(|&(i, _)| tail[i..].starts_with(close) || tail[i..].starts_with(open))
                .map_or(self.raw.len(), |(i, _)| after_open + i);
            let closed = self.raw[boundary..].starts_with(close);
            let end = if closed {
                boundary + close.len()
            } else {
                boundary
            };
            if scan.sites.len() + scan.issues >= MAX_SITES || end - start > MAX_MARKER_BYTES {
                return Err(Error::TooLarge);
            }
            let first = self.chunks.partition_point(|c| c.range.end <= start);
            let last = self.chunks.partition_point(|c| c.range.start < end);
            let chunks = &self.chunks[first..last];
            if chunks.iter().any(|c| c.visible_offset.is_none()) {
                return Err(BAD);
            }
            let project = |c: &Chunk<'_>, at: usize| -> Result<usize> {
                Ok(c.visible_offset.ok_or(BAD)? + (at - c.range.start))
            };
            let range = project(chunks.first().ok_or(BAD)?, start)?
                ..project(chunks.last().ok_or(BAD)?, end)?;
            let parsed = if closed {
                check_range(chunks).and_then(|()| syntax.marker(&self.raw[start..end]))
            } else {
                Err(BAD)
            };
            offset = end;
            let Ok((site, pages)) = parsed else {
                self.visible.as_mut().ok_or(BAD)?.issues.push(range);
                scan.issues += 1;
                continue;
            };
            for (i, chunk) in chunks.iter().enumerate() {
                let local = start.saturating_sub(chunk.range.start)
                    ..(end.min(chunk.range.end) - chunk.range.start);
                scan.cuts.push(Cut {
                    element: chunk.element.range().start,
                    local,
                    insert: (i == 0).then_some(scan.sites.len()),
                });
            }
            if let Some(p) = &mut self.visible {
                p.sites.push((range, scan.sites.len()));
            }
            if !pages.is_empty() {
                scan.group_pages.insert(scan.sites.len(), pages);
            }
            scan.sites.push(site);
        }
        if let (Some(lines), Some(p)) = (preview, self.visible.take()) {
            lines.push(p);
        }
        self.raw.clear();
        self.chunks.clear();
        Ok(())
    }
}
