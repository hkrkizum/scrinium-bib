//! Map ODF text fragments to the same UTF-8 marker ranges as Word runs.
use super::{BAD, CONTENT, FO, STYLE, TEXT, body};
use crate::{
    Error, Result,
    draft::{
        Emphasis, Paragraph, Scan,
        reading::{Chunk, Line},
    },
    package::{self, Parts},
};
use roxmltree::Node;
use std::collections::HashMap;

const TABLE: &str = "urn:oasis:names:tc:opendocument:xmlns:table:1.0";

pub(super) fn paragraph(n: Node<'_, '_>) -> bool {
    n.has_tag_name((TEXT, "p")) || n.has_tag_name((TEXT, "h"))
}

fn primary(node: Node<'_, '_>, body: Node<'_, '_>) -> bool {
    for owner in node.ancestors().skip(1) {
        if owner == body {
            return true;
        }
        let name = owner.tag_name();
        if !matches!(
            (name.namespace(), name.name()),
            (
                Some(TEXT),
                "section" | "list" | "list-item" | "list-header" | "numbered-paragraph"
            ) | (
                Some(TABLE),
                "table"
                    | "table-row"
                    | "table-cell"
                    | "table-rows"
                    | "table-header-rows"
                    | "table-row-group"
            )
        ) || ["number-columns-repeated", "number-rows-repeated"]
            .iter()
            .any(|key| owner.attribute((TABLE, *key)).is_some_and(|v| v != "1"))
        {
            return false;
        }
    }
    false
}

fn styles(tree: &roxmltree::Document<'_>, map: &mut HashMap<String, Emphasis>) {
    for style in tree
        .descendants()
        .filter(|n| n.has_tag_name((STYLE, "style")))
    {
        let Some(name) = style.attribute((STYLE, "name")) else {
            continue;
        };
        if let Some(p) = style
            .children()
            .find(|n| n.has_tag_name((STYLE, "text-properties")))
        {
            let position = p.attribute((STYLE, "text-position")).unwrap_or_default();
            map.insert(
                name.into(),
                Emphasis {
                    bold: p.attribute((FO, "font-weight")) == Some("bold"),
                    italic: p.attribute((FO, "font-style")) == Some("italic"),
                    superscript: position.starts_with("super"),
                    subscript: position.starts_with("sub"),
                },
            );
        }
    }
}

fn allowed(fragment: Node<'_, '_>, p: Node<'_, '_>) -> bool {
    if !fragment.is_text() && !fragment.has_tag_name((TEXT, "s")) {
        return false;
    }
    for owner in fragment.ancestors().skip(1) {
        if owner == p {
            return true;
        }
        if !owner.has_tag_name((TEXT, "span")) {
            return false;
        }
    }
    false
}

fn check(chunks: &[Chunk<'_>], p: Node<'_, '_>, barriers: &[usize]) -> Result<()> {
    let first = chunks.first().ok_or(BAD)?.element.range().start;
    let last = chunks.last().ok_or(BAD)?.element.range().start;
    let i = barriers.partition_point(|&b| b < first);
    if barriers.get(i).is_some_and(|&b| b <= last) || !chunks.iter().all(|c| allowed(c.element, p))
    {
        return Err(BAD);
    }
    Ok(())
}

fn spacing(n: Node<'_, '_>, budget: &mut usize) -> Result<String> {
    let count = n
        .attribute((TEXT, "c"))
        .unwrap_or("1")
        .parse::<usize>()
        .map_err(|_| BAD)?;
    if count == 0 {
        return Err(BAD);
    }
    *budget = budget.checked_sub(count).ok_or(Error::TooLarge)?;
    Ok(" ".repeat(count))
}

pub(crate) fn scan(parts: &Parts, mut preview: Option<&mut Vec<Paragraph>>) -> Result<Scan> {
    let doc = package::parse(package::text(parts, CONTENT)?)?;
    let body = body(doc.root_element())?;
    let mut formatting = HashMap::new();
    if preview.is_some() {
        if parts.contains_key("styles.xml") {
            styles(
                &package::parse(package::text(parts, "styles.xml")?)?,
                &mut formatting,
            );
        }
        styles(&doc, &mut formatting);
    }
    let mut scan = Scan::default();
    let mut budget = package::MAX_XML;
    let mut line = Line::default();
    let mut barriers = Vec::new();
    for p in doc.descendants().filter(|&n| paragraph(n)) {
        let main = primary(p, body);
        line.visible = (main && preview.is_some()).then(Paragraph::default);
        barriers.clear();
        let mut skip = 0;
        for n in p.descendants().skip(1) {
            if n.range().start < skip {
                continue;
            }
            if n.is_text() {
                let style = n
                    .ancestors()
                    .take_while(|&a| a != p.parent().unwrap_or(p))
                    .filter_map(|a| a.attribute((TEXT, "style-name")))
                    .find_map(|name| formatting.get(name))
                    .copied()
                    .unwrap_or_default();
                line.fragment(n, n.text().unwrap_or_default(), style);
                continue;
            }
            if n.has_tag_name((TEXT, "span")) {
                continue;
            }
            if n.has_tag_name((TEXT, "s")) {
                if n.has_children() {
                    return Err(BAD);
                }
                let spaces = spacing(n, &mut budget)?;
                line.fragment(n, &spaces, Emphasis::default());
                continue;
            }
            // A marker may cross ordinary spans, never a note, bookmark,
            // field, hyperlink, line break, comment or nested paragraph.
            barriers.push(n.range().start);
            if paragraph(n) {
                skip = n.range().end;
            } else if n.has_tag_name((TEXT, "line-break")) {
                line.fragment(n, "\n", Emphasis::default());
            } else if n.has_tag_name((TEXT, "tab")) {
                line.fragment(n, "\t", Emphasis::default());
            }
        }
        line.finish(
            |chunks| check(chunks, p, &barriers),
            &mut scan,
            preview.as_deref_mut(),
            main,
        )?;
    }
    Ok(scan)
}
