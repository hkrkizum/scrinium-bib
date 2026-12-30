//! Keep decoded marker offsets independent of the visible text projection.
//! A hidden run must not leak via a diagnostic or get spliced into a key.
use super::{DOC, W, kind, visibility};
use crate::{
    model::{Error, Result},
    package::{self, Parts},
    scan::{Chunk, Emphasis, Line, Paragraph, Scan},
    syntax::Syntax,
};
use roxmltree::Node;
use std::ops::Range;

const BAD: Error = Error::Unsupported;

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

// Word often fragments even one key across runs, proofing marks, or several
// text nodes in the same run. A matching interval may not cross a break,
// bookmark, comment boundary, hyperlink, equation, drawing, or another field.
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

pub(crate) fn scan(
    parts: &Parts,
    syntax: &Syntax,
    mut preview: Option<&mut Vec<Paragraph>>,
    saved: &[Range<usize>],
) -> Result<Scan> {
    let styles = visibility::Visibility::read(parts)?;
    let mut scan = Scan::default();
    for path in parts.keys().filter(|p| super::word_xml(p)) {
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
