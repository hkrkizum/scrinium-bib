//! Keep decoded marker offsets independent of the visible text projection.
//! A hidden run must not leak via a diagnostic or get spliced into a key.
use super::{
    BAD, Cut, DOC, Error, MAX_MARKER_BYTES, MAX_SITES, Parts, Range, Result, Scan, Syntax, W, kind,
    package, visibility,
};

use roxmltree::Node;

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

impl Emphasis {
    fn read(run: Node<'_, '_>) -> Self {
        let mut style = Self::default();
        for prop in run
            .children()
            .filter(|&n| kind(n) == "rPr")
            .flat_map(|pr| pr.children())
        {
            let value = prop.attribute((W, "val"));
            let enabled = matches!(value, None | Some("1" | "true" | "on"));
            match kind(prop) {
                "b" => style.bold = enabled,
                "i" => style.italic = enabled,
                "vertAlign" => {
                    style.superscript = value == Some("superscript");
                    style.subscript = value == Some("subscript");
                }
                _ => {}
            }
        }
        style
    }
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

// Word often fragments even one key across runs, proofing marks, or several
// text nodes in the same run. A matching interval may not cross a break,
// bookmark, comment boundary, hyperlink, equation, drawing, or another field.
pub(crate) struct Chunk<'a> {
    pub(crate) element: Node<'a, 'a>,
    range: Range<usize>,
    visible_offset: Option<usize>,
}

fn check(nodes: &[Node<'_, '_>], chunks: &[Chunk<'_>]) -> Result<()> {
    for chunk in chunks {
        let t = chunk.element;
        let r = t.parent_element().ok_or(BAD)?;
        if kind(r) != "r"
            || t.children().any(|c| !c.is_text())
            || !r.parent_element().is_some_and(body_paragraph)
        {
            return Err(BAD);
        }
    }
    let start = chunks.first().ok_or(BAD)?.element.range().end;
    let end = chunks.last().ok_or(BAD)?.element.range().start;
    let first = nodes.partition_point(|n| n.range().start < start);
    for &n in nodes[first..].iter().take_while(|n| n.range().start < end) {
        // Word records its previous pagination inside runs. This has no
        // text position of its own, unlike an author-inserted w:br.
        if kind(n) == "lastRenderedPageBreak"
            && !n.has_children()
            && n.parent_element().is_some_and(|r| kind(r) == "r")
        {
            continue;
        }
        if !matches!(kind(n), "r" | "rPr" | "t" | "proofErr")
            && !n.ancestors().any(|a| kind(a) == "rPr")
        {
            return Err(BAD);
        }
    }
    Ok(())
}

#[derive(Default)]
pub(crate) struct Line<'a> {
    raw: String,
    chunks: Vec<Chunk<'a>>,
    pub(crate) visible: Option<Paragraph>,
}

impl<'a> Line<'a> {
    fn append(&mut self, node: Node<'a, 'a>, visible: bool, style: Emphasis) {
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

fn body_paragraph(p: Node<'_, '_>) -> bool {
    kind(p) == "p"
        && p.ancestors()
            .skip(1)
            .find(|&n| !matches!(kind(n), "tc" | "tr" | "tbl"))
            .is_some_and(|body| {
                kind(body) == "body" && body.parent_element() == Some(p.document().root_element())
            })
}

fn body_run(node: Node<'_, '_>) -> bool {
    let Some(run) = node.parent_element().filter(|&n| kind(n) == "r") else {
        return false;
    };
    in_body_paragraph(run)
}

fn in_body_paragraph(run: Node<'_, '_>) -> bool {
    let mut parent = run.parent_element();
    if let Some(link) = parent.filter(|&n| kind(n) == "hyperlink") {
        parent = link.parent_element();
    }
    parent.is_some_and(body_paragraph)
}

pub(super) fn scan(
    parts: &Parts,
    syntax: &Syntax,
    mut preview: Option<&mut Vec<Paragraph>>,
    saved: &[Range<usize>],
) -> Result<Scan> {
    let styles = visibility::Visibility::read(parts)?;
    let mut scan = Scan::default();
    for path in parts.keys().filter(|p| package::word_xml(p)) {
        let doc = package::parse(package::text(parts, path)?)?;
        let nodes = doc
            .descendants()
            .filter(|n| n.is_element())
            .collect::<Vec<_>>();
        let hidden = styles.owners(&nodes);
        let main = path == DOC;
        let collect = main && preview.is_some();
        let mut line = Line::default();
        let mut current = None;
        let mut in_field = false;
        let mut style = Emphasis::default();
        for &node in &nodes {
            let name = kind(node);
            // Scan each run once, even for many text nodes in one run.
            // Nested text boxes cannot change the enclosing run's style.
            if collect && name == "r" && in_body_paragraph(node) {
                style = Emphasis::read(node);
                continue;
            }
            if name == "fldChar" {
                in_field = node.attribute((W, "fldCharType")) != Some("end");
                continue;
            }
            // Layout-only elements may add visible space, but they must
            // never split a marker differently in the strict scanner.
            if collect && matches!(name, "tab" | "br" | "cr") {
                if !in_field
                    && body_run(node)
                    && !styles.unsafe_text(node, &hidden)
                    && let Some(p) = &mut line.visible
                {
                    p.text.push(if name == "tab" { '\t' } else { '\n' });
                }
                continue;
            }
            if name != "t" && !(collect && body_paragraph(node)) {
                continue;
            }
            if main && !saved.is_empty() {
                let start = node.range().start;
                let next = saved.partition_point(|r| r.end <= start);
                if saved.get(next).is_some_and(|r| r.contains(&start)) {
                    continue;
                }
            }
            let parent = node.ancestors().find(|&a| kind(a) == "p");
            if current != parent {
                line.finish(
                    |chunks| check(&nodes, chunks),
                    syntax,
                    &mut scan,
                    preview.as_deref_mut(),
                    main,
                )?;
                current = parent;
                if collect && parent.is_some_and(body_paragraph) {
                    line.visible = Some(Paragraph::default());
                }
            }
            if name == "t" {
                let concealed = styles.unsafe_text(node, &hidden);
                scan.concealed |= concealed;
                // Outside the main story, check the text left after masking
                // concealed runs, even though it has no preview paragraph.
                let visible = !concealed && (!main || (!in_field && body_run(node)));
                line.append(node, visible, style);
            }
        }
        line.finish(
            |chunks| check(&nodes, chunks),
            syntax,
            &mut scan,
            preview.as_deref_mut(),
            main,
        )?;
    }
    Ok(scan)
}
