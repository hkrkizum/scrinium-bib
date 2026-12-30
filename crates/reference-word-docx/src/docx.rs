//! Validate the Word main part and its OPC content declarations.
pub(crate) mod reading;
pub(crate) mod visibility;

use crate::{
    model::{Error, Result},
    package::{OFFICE, Parts, TYPES, parse, text},
};
use roxmltree::Node;
use std::collections::HashSet;

pub(super) const DOC: &str = "word/document.xml";
pub(super) const RELS: &str = "word/_rels/document.xml.rels";
pub(super) const CONTENT: &str = "http://schemas.openxmlformats.org/package/2006/content-types";
pub(super) const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

// OPC part names compare ASCII case-insensitively. Scan and mask the same
// parts even when the archive uses noncanonical casing for a secondary story.
pub(super) fn word_xml(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.starts_with("word/") && lower.ends_with(".xml")
}

pub(super) fn kind<'a>(node: Node<'a, 'a>) -> &'a str {
    if node.tag_name().namespace() == Some(W) {
        node.tag_name().name()
    } else {
        ""
    }
}

pub(super) fn validate(parts: &Parts) -> Result<()> {
    let types = parse(text(parts, TYPES)?)?;
    if !types.root_element().has_tag_name((CONTENT, "Types")) {
        return Err(Error::Invalid);
    }
    let mut main = 0;
    let mut names = HashSet::new();
    let mut defaults = HashSet::new();
    for node in types.root_element().children().filter(|n| n.is_element()) {
        let ty = node.attribute("ContentType").ok_or(Error::Invalid)?;
        if node.has_tag_name((CONTENT, "Override")) {
            let path = node
                .attribute("PartName")
                .and_then(|s| s.strip_prefix('/'))
                .ok_or(Error::Invalid)?;
            if !names.insert(path.to_ascii_lowercase()) || !parts.contains_key(path) {
                return Err(Error::Invalid);
            }
        } else if node.has_tag_name((CONTENT, "Default")) {
            let ext = node
                .attribute("Extension")
                .ok_or(Error::Invalid)?
                .to_ascii_lowercase();
            if !defaults.insert(ext) {
                return Err(Error::Invalid);
            }
        } else {
            return Err(Error::Invalid);
        }
        if ty.to_ascii_lowercase().contains("macroenabled") {
            return Err(Error::Unsupported);
        }
        if node.attribute("PartName") == Some("/word/document.xml") {
            if ty
                != "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"
            {
                return Err(Error::Unsupported);
            }
            main += 1;
        }
    }
    let rels = parse(text(parts, "_rels/.rels")?)?;
    let docs = rels
        .root_element()
        .children()
        .filter(|n| n.attribute("Type") == Some(&format!("{OFFICE}officeDocument")))
        .filter_map(|n| n.attribute("Target"))
        .collect::<Vec<_>>();
    if !defaults.contains("xml")
        || !defaults.contains("rels")
        || !parts.contains_key(DOC)
        || main != 1
        || docs.len() != 1
        || docs[0].trim_start_matches('/') != DOC
    {
        return Err(Error::Invalid);
    }
    Ok(())
}
