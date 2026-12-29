//! Read bracketed project citations directly from a saved, unmodified DOCX.
//! Offsets always refer to decoded UTF-8 text, never to escaped XML bytes.
mod binding;

use crate::{
    Document, Error, Result,
    fields::{W, kind},
    package::{self, DOC, Parts},
};
use reference_citation::quarto::valid_key;
use roxmltree::Node;
use std::{collections::HashSet, ops::Range, path::Path};

const BAD: Error = Error::Unsupported;
const MAX_SITES: usize = 10_000;
/// Maximum project references in one native Word CITATION group.
pub const MAX_GROUP: usize = 20;
/// Maximum UTF-8 length of one bracketed citation, including delimiters.
pub const MAX_MARKER_BYTES: usize = 8192;

/// One marker in reading order, before project resolution.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Site {
    /// Literal marker, including the brackets, without surrounding prose.
    pub text: String,
    /// Project aliases in the requested citation order.
    pub keys: Vec<String>,
    /// Page number or inclusive range, only for a single citation.
    pub page: Option<String>,
}

/// A validated manuscript snapshot with zero or more unbound sites.
pub struct Draft {
    document: Document,
    scan: Scan,
}

impl Draft {
    /// Inspect project markers without starting Word or opening a library.
    pub fn open(path: &Path) -> Result<Self> {
        Self::from_document(Document::open(path)?)
    }

    /// Inspect an existing input snapshot without racing another read.
    pub fn from_document(document: Document) -> Result<Self> {
        let info = document.inventory();
        if !info.citations.is_empty()
            || info.bibliography.is_some()
            || info.state.is_some()
            || !info.sources.is_empty()
        {
            return Err(Error::Foreign);
        }
        let scan = scan(&document.parts)?;
        Ok(Self { document, scan })
    }

    /// Valid markers, including repeated works.
    pub fn sites(&self) -> &[Site] {
        &self.scan.sites
    }

    /// Confirm that the draft still matches the reviewed file.
    pub fn check_current(&self) -> Result<()> {
        self.document.check_current()
    }
}

fn page(value: &str) -> Result<String> {
    let number = |s: &str| {
        let s = s.trim();
        if !s.bytes().all(|b| b.is_ascii_digit()) {
            return Err(BAD);
        }
        s.parse::<u32>().ok().filter(|&n| n != 0).ok_or(BAD)
    };
    let locator = value.trim();
    if let Some(n) = locator.strip_prefix("p.") {
        return Ok(number(n)?.to_string());
    }
    let (first, last) = locator
        .strip_prefix("pp.")
        .and_then(|s| s.split_once(['-', '\u{2013}']))
        .ok_or(BAD)?;
    let (first, last) = (number(first)?, number(last)?);
    if last < first {
        return Err(BAD);
    }
    Ok(format!("{first}-{last}"))
}

fn marker(text: &str) -> Result<Site> {
    let body = &text[1..text.len() - 1];
    let (names, page) = match body.split_once(',') {
        Some((names, locator)) => (names, Some(page(locator)?)),
        None => (body, None),
    };
    let mut keys = vec![];
    for item in names.split(';') {
        let key = item.trim().strip_prefix('@').ok_or(BAD)?;
        if keys.len() >= MAX_GROUP || !valid_key(key) || keys.iter().any(|k| k == key) {
            return Err(BAD);
        }
        keys.push(key.to_owned());
    }
    if keys.len() > 1 && page.is_some() {
        return Err(BAD);
    }
    Ok(Site {
        text: text.into(),
        keys,
        page,
    })
}

// Word often fragments even one key across runs, proofing marks, or several
// text nodes in the same run. A matching interval may not cross a break,
// bookmark, comment boundary, hyperlink, equation, drawing, or another field.
struct Chunk<'a> {
    element: Node<'a, 'a>,
    range: Range<usize>,
    unsafe_text: bool,
}

fn check(nodes: &[Node<'_, '_>], chunks: &[Chunk<'_>]) -> Result<()> {
    for chunk in chunks {
        let t = chunk.element;
        let r = t.parent_element().ok_or(BAD)?;
        if chunk.unsafe_text
            || kind(r) != "r"
            || t.children().any(|c| !c.is_text())
            || !r.parent_element().is_some_and(|p| {
                kind(p) == "p"
                    && p.ancestors().skip(1).all(|n| {
                        !n.is_element()
                            || matches!(kind(n), "body" | "document" | "tc" | "tr" | "tbl")
                    })
            })
        {
            return Err(BAD);
        }
    }
    let start = chunks.first().ok_or(BAD)?.element.range().end;
    let end = chunks.last().ok_or(BAD)?.element.range().start;
    let first = nodes.partition_point(|n| n.range().start < start);
    for &n in nodes[first..].iter().take_while(|n| n.range().start < end) {
        if !matches!(kind(n), "r" | "rPr" | "t" | "proofErr")
            && !n.ancestors().any(|a| kind(a) == "rPr")
        {
            return Err(BAD);
        }
    }
    Ok(())
}

#[derive(Default)]
struct Scan {
    sites: Vec<Site>,
    cuts: Vec<Cut>,
}

// Each cut touches exactly one w:t element. Only the first cut of a
// fragmented marker receives the field. Other cuts remove continuation text.
struct Cut {
    element: usize,
    local: Range<usize>,
    insert: Option<usize>,
}

fn paragraph(
    nodes: &[Node<'_, '_>],
    text: &str,
    chunks: &[Chunk<'_>],
    main: bool,
    scan: &mut Scan,
) -> Result<()> {
    let mut offset = 0;
    while let Some(index) = text[offset..].find("[@") {
        if !main {
            return Err(BAD);
        }
        let start = offset + index;
        let end = start + text[start..].find(']').ok_or(BAD)? + 1;
        if scan.sites.len() >= MAX_SITES || end - start > MAX_MARKER_BYTES {
            return Err(Error::TooLarge);
        }
        let first = chunks.partition_point(|c| c.range.end <= start);
        let last = chunks.partition_point(|c| c.range.start < end);
        check(nodes, &chunks[first..last])?;
        for (i, chunk) in chunks[first..last].iter().enumerate() {
            let local = start.saturating_sub(chunk.range.start)
                ..(end.min(chunk.range.end) - chunk.range.start);
            scan.cuts.push(Cut {
                element: chunk.element.range().start,
                local,
                insert: (i == 0).then_some(scan.sites.len()),
            });
        }
        scan.sites.push(marker(&text[start..end])?);
        offset = end;
    }
    Ok(())
}

fn scan(parts: &Parts) -> Result<Scan> {
    let mut scan = Scan::default();
    for path in parts
        .keys()
        .filter(|p| p.starts_with("word/") && p.ends_with(".xml"))
    {
        let doc = package::parse(package::text(parts, path)?)?;
        let nodes = doc
            .descendants()
            .filter(|n| n.is_element())
            .collect::<Vec<_>>();
        // A field receives new visible runs in all three exports. Never
        // expose a hidden marker, even if only one fragment is hidden.
        let hidden = nodes
            .iter()
            .filter(|&&n| {
                matches!(kind(n), "vanish" | "webHidden" | "specVanish")
                    && !matches!(n.attribute((W, "val")), Some("false" | "off" | "0"))
            })
            .filter_map(|n| {
                let props = n.parent_element()?;
                (kind(props) == "rPr")
                    .then(|| props.parent_element())
                    .flatten()
                    .map(|r| r.id())
            })
            .collect::<HashSet<_>>();
        let mut text = String::new();
        let mut chunks = vec![];
        let mut current = None;
        let mut in_field = false;
        for &node in &nodes {
            match kind(node) {
                "fldChar" => {
                    in_field = node.attribute((W, "fldCharType")) != Some("end");
                }
                "t" => {
                    let parent = node.ancestors().find(|&a| kind(a) == "p");
                    if current != parent {
                        paragraph(&nodes, &text, &chunks, path == DOC, &mut scan)?;
                        current = parent;
                        text.clear();
                        chunks.clear();
                    }
                    let start = text.len();
                    for child in node.children().filter(|c| c.is_text()) {
                        text.push_str(child.text().unwrap_or_default());
                    }
                    chunks.push(Chunk {
                        element: node,
                        range: start..text.len(),
                        unsafe_text: in_field
                            || node
                                .parent_element()
                                .is_some_and(|r| hidden.contains(&r.id())),
                    });
                }
                _ => {}
            }
        }
        paragraph(&nodes, &text, &chunks, path == DOC, &mut scan)?;
    }
    Ok(scan)
}
