//! ODF text packages. Patch only content.xml and remove Writer's stale preview.
//! Do not convert through OOXML or interpret extension-specific reference marks.
pub(crate) mod reading;
pub(crate) mod write;

use crate::{
    model::{Error, Result},
    package::{self, Parts},
    syntax::Syntax,
};
use roxmltree::Node;
use std::io::Cursor;

// ODF 1.3 Part 2 requires this part first and uncompressed.
pub(super) const MIMETYPE: &str = "mimetype";
const MIME: &str = "application/vnd.oasis.opendocument.text";
const CONTENT: &str = "content.xml";
const THUMBNAIL: &str = "Thumbnails/thumbnail.png";
const DIRECTORY: &str = "META-INF/manifest.xml";
const OFFICE: &str = "urn:oasis:names:tc:opendocument:xmlns:office:1.0";
const TEXT: &str = "urn:oasis:names:tc:opendocument:xmlns:text:1.0";
const STYLE: &str = "urn:oasis:names:tc:opendocument:xmlns:style:1.0";
const FO: &str = "urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0";
const MANIFEST: &str = "urn:oasis:names:tc:opendocument:xmlns:manifest:1.0";
const XLINK: &str = "http://www.w3.org/1999/xlink";
const BAD: Error = Error::Unsupported;

pub(super) fn proof(input: Vec<u8>) -> Result<Vec<u8>> {
    // Repack nonstandard archives for renderers that sniff the first local header.
    if input.get(30..38) == Some(b"mimetype")
        && input.get(38..38 + MIME.len()) == Some(MIME.as_bytes())
    {
        return Ok(input);
    }
    // Proof::read already checked the digest of this exact validated package.
    // Repacking it must not reapply a different project's delimiter rules.
    let parts = package::archive(&input)?;
    Ok(package::encode(Cursor::new(Vec::new()), &parts, Some(MIMETYPE))?.into_inner())
}

fn forbidden_path(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with("basic/")
        || lower.starts_with("scripts/")
        || (lower.starts_with("meta-inf/") && lower.ends_with("signatures.xml"))
}

fn manifest(parts: &Parts) -> Result<()> {
    let doc = package::parse(package::text(parts, DIRECTORY)?)?;
    if !doc.root_element().has_tag_name((MANIFEST, "manifest")) {
        return Err(Error::Invalid);
    }
    let mut root = false;
    let mut content = false;
    for n in doc.descendants().filter(Node::is_element) {
        if n.has_tag_name((MANIFEST, "encryption-data")) {
            return Err(BAD);
        }
        if !n.has_tag_name((MANIFEST, "file-entry")) {
            continue;
        }
        let path = n.attribute((MANIFEST, "full-path")).ok_or(Error::Invalid)?;
        let mime = n
            .attribute((MANIFEST, "media-type"))
            .ok_or(Error::Invalid)?;
        match path {
            "/" if !root && mime == MIME => root = true,
            CONTENT if !content && mime == "text/xml" => content = true,
            "/" | CONTENT => return Err(Error::Invalid),
            _ if forbidden_path(path) || mime.contains("basic-library") => return Err(BAD),
            _ => {}
        }
    }
    if !root || !content {
        return Err(Error::Invalid);
    }
    Ok(())
}

fn check_element(node: Node<'_, '_>, parts: &Parts) -> Result<()> {
    let kind = node.tag_name().name();
    if matches!(
        kind,
        "reference-mark"
            | "reference-mark-start"
            | "reference-mark-end"
            | "bibliography"
            | "bibliography-mark"
    ) || node.attributes().any(|a| {
        a.name() == "name" && (a.value() == "ScriniumBib" || a.value().starts_with("ZOTERO_"))
    }) {
        return Err(Error::Foreign);
    }
    if matches!(
        kind,
        "tracked-changes"
            | "change"
            | "change-start"
            | "change-end"
            | "hidden-text"
            | "hidden-paragraph"
            | "conditional-text"
            | "event-listener"
            | "script"
            | "applet"
            | "plugin"
            | "object-ole"
            | "floating-frame"
            | "dde-connection"
            | "section-source"
    ) || matches!(
        node.attribute((TEXT, "display")),
        Some("none" | "condition" | "false")
    ) || node
        .attribute((TEXT, "protected"))
        .is_some_and(|v| matches!(v, "true" | "1"))
    {
        return Err(BAD);
    }
    if let Some(link) = node.attribute((XLINK, "href")) {
        let local = link.strip_prefix("./").unwrap_or(link);
        // Do not strip a thumbnail being reused as a live image or link.
        if local == THUMBNAIL {
            return Err(BAD);
        }
        if !link.starts_with('#')
            && !link.is_empty()
            && !parts.contains_key(local)
            && !(kind == "object" && parts.contains_key(&format!("{local}/content.xml")))
            && !(kind == "a"
                && link.split_once(':').is_some_and(|(scheme, _)| {
                    matches!(
                        scheme.to_ascii_lowercase().as_str(),
                        "http" | "https" | "mailto"
                    )
                }))
        {
            return Err(BAD);
        }
    }
    Ok(())
}

fn body<'a>(root: Node<'a, 'a>) -> Result<Node<'a, 'a>> {
    let mut bodies = root.children().filter(|n| n.has_tag_name((OFFICE, "body")));
    let body = bodies.next().ok_or(Error::Invalid)?;
    let mut children = body.children().filter(Node::is_element);
    let text = children.next().ok_or(Error::Invalid)?;
    if bodies.next().is_some()
        || children.next().is_some()
        || !text.has_tag_name((OFFICE, "text"))
        || !root.has_tag_name((OFFICE, "document-content"))
    {
        return Err(Error::Invalid);
    }
    Ok(text)
}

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
fn scanned_text(n: Node<'_, '_>) -> bool {
    n.ancestors()
        .skip(1)
        .find(|&a| !inline(a))
        .is_some_and(paragraph)
}

pub(super) fn validate(parts: &Parts, syntax: &Syntax) -> Result<()> {
    let (open, _) = syntax.delimiters();
    if parts.contains_key(package::TYPES)
        || package::text(parts, MIMETYPE)? != MIME
        || !parts.contains_key(CONTENT)
    {
        return Err(Error::Invalid);
    }
    manifest(parts)?;
    for name in parts.keys() {
        if forbidden_path(name) {
            return Err(BAD);
        }
        if !name.ends_with(".xml") {
            continue;
        }
        let xml = package::text(parts, name)?;
        let doc = package::parse(xml)?;
        if name == CONTENT {
            // A merged CDATA/text node has no single reliable source range.
            if xml.contains("<![CDATA[") {
                return Err(BAD);
            }
            body(doc.root_element())?;
        }
        let mut hidden = String::new();
        for node in doc.descendants() {
            if node.is_element() {
                if node.ancestors().nth(128).is_some() {
                    return Err(Error::TooLarge);
                }
                check_element(node, parts)?;
            }
            if node.is_text() {
                // Hidden inline metadata may split one delimiter across
                // many descendants, including outside content.xml.
                if name == CONTENT && scanned_text(node) {
                    if hidden.contains(open) {
                        return Err(BAD);
                    }
                    hidden.clear();
                } else {
                    hidden.push_str(node.text().unwrap_or_default());
                }
            }
        }
        if hidden.contains(open) {
            return Err(BAD);
        }
    }
    Ok(())
}
