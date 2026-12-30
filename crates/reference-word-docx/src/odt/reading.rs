//! Map ODF text fragments to the same UTF-8 marker ranges as Word runs.
use super::{BAD, CONTENT, FO, OFFICE, STYLE, TEXT, body};
use crate::{
    Error, Result,
    draft::{
        Emphasis, Paragraph, Scan, Syntax,
        reading::{Chunk, Line},
    },
    package::{self, Parts},
};
use roxmltree::Node;
use std::collections::HashMap;

const TABLE: &str = "urn:oasis:names:tc:opendocument:xmlns:table:1.0";

fn paragraph(n: Node<'_, '_>) -> bool {
    n.has_tag_name((TEXT, "p")) || n.has_tag_name((TEXT, "h"))
}

// Only ordinary spans and hyperlink labels are part of the paragraph's
// selectable text. An annotation, note or drawing owns a separate subtree,
// even when its metadata consists of bare text rather than paragraphs.
fn inline(n: Node<'_, '_>) -> bool {
    n.has_tag_name((TEXT, "span")) || n.has_tag_name((TEXT, "a"))
}

// Keep the package-level guard in sync with the projection. Any text node
// excluded here still needs to be checked for unsupported markers.
pub(super) fn scanned_text(n: Node<'_, '_>) -> bool {
    n.ancestors()
        .skip(1)
        .find(|&a| !inline(a))
        .is_some_and(paragraph)
}

// A cell's displayed paragraph may be a cache of a formula or an attribute.
// Never patch a cached value, a repeated occurrence, or a protected ancestor.
// Writer declares ordinary editable cells as strings without a stored value.
fn restricted_table(n: Node<'_, '_>) -> bool {
    n.attributes().any(|a| match (a.namespace(), a.name()) {
        (Some(TABLE), "protected") => !matches!(a.value(), "false" | "0"),
        (Some(TABLE), "visibility") => a.value() != "visible",
        (Some(TABLE), "display") => !matches!(a.value(), "true" | "1"),
        (Some(TABLE), "formula" | "protection-key") => true,
        (Some(TABLE), "number-columns-repeated" | "number-rows-repeated") => a.value() != "1",
        (Some(OFFICE), "value-type") => a.value() != "string",
        (
            Some(OFFICE),
            "value" | "string-value" | "boolean-value" | "date-value" | "time-value" | "currency",
        ) => true,
        _ => false,
    })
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
        ) || (name.namespace() == Some(TABLE) && restricted_table(owner))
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

pub(crate) fn scan(
    parts: &Parts,
    syntax: &Syntax,
    mut preview: Option<&mut Vec<Paragraph>>,
) -> Result<Scan> {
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
            // Writer may cache an automatic page boundary inside a word.
            // Keep the hint in the XML without treating it as a hard break.
            if n.has_tag_name((TEXT, "span"))
                || (n.has_tag_name((TEXT, "soft-page-break")) && !n.has_children())
            {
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
            if !inline(n) {
                skip = n.range().end;
            }
            if n.has_tag_name((TEXT, "line-break")) {
                line.fragment(n, "\n", Emphasis::default());
            } else if n.has_tag_name((TEXT, "tab")) {
                line.fragment(n, "\t", Emphasis::default());
            }
        }
        line.finish(
            |chunks| check(chunks, p, &barriers),
            syntax,
            &mut scan,
            preview.as_deref_mut(),
            main,
        )?;
    }
    Ok(scan)
}
