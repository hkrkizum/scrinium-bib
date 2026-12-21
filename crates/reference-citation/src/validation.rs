//! Structural preflight shared by catalog import and the renderer.
//! XML links are identifiers only. No external resources are resolved.

use std::collections::HashMap;

use roxmltree::{Document, Node, ParsingOptions};

use crate::{Error, Result};

pub(crate) const MAX_BYTES: usize = 1024 * 1024;
const CSL: &str = "http://purl.org/net/xbiblio/csl";

/// Whether a value fits the local CSL identity and persistence constraints.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 2048 && !id.chars().any(|c| c.is_control() || c.is_whitespace())
}

/// Accept a language and optional BCP 47 subtags, without path separators.
pub fn valid_locale(tag: &str) -> bool {
    let mut parts = tag.split('-');
    tag.len() <= 35
        && parts.next().is_some_and(|p| {
            (2..=8).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphabetic())
        })
        && parts.all(|p| (1..=8).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric()))
}

fn invalid(message: &str) -> Error {
    Error::Invalid(message.to_owned())
}

/// Check size, namespaces, structural and expansion limits before deserialization.
/// The processor must subsequently parse the document as a supported CSL style.
pub fn validate(xml: &str) -> Result<()> {
    document(xml).map(|_| ())
}

pub(crate) fn document(xml: &str) -> Result<Document<'_>> {
    if xml.len() > MAX_BYTES {
        return Err(invalid("CSL exceeds 1 MiB"));
    }
    let options = ParsingOptions {
        nodes_limit: 30_000,
        allow_dtd: false,
        entity_resolver: None,
    };
    let doc = Document::parse_with_options(xml, options).map_err(|e| invalid(&e.to_string()))?;
    let root = doc.root_element();
    if !root.has_tag_name((CSL, "style"))
        || !matches!(root.attribute("version"), Some("1.0" | "1.0.1" | "1.0.2"))
        || root
            .attribute("default-locale")
            .is_some_and(|tag| !valid_locale(tag))
    {
        return Err(invalid("Expected CSL 1.0 style and a valid default locale"));
    }
    let mut definitions = HashMap::new();
    for node in doc.descendants() {
        if node.is_pi() {
            return Err(invalid("Processing instructions are not permitted"));
        }
        if !node.is_element() {
            continue;
        }
        if node.ancestors().take(26).count() > 25 {
            return Err(invalid("CSL nesting limit exceeded"));
        }
        if node.tag_name().namespace() != Some(CSL)
            || !known(node.tag_name().name())
            || node.attributes().any(|attr| {
                attr.namespace()
                    .is_some_and(|ns| ns != roxmltree::NS_XML_URI || attr.name() != "lang")
            })
        {
            return Err(invalid("Unsupported CSL element or namespace"));
        }
        if node.has_tag_name("macro") {
            let name = node
                .attribute("name")
                .ok_or_else(|| invalid("Unnamed CSL macro"))?;
            if node.parent_element() != Some(root)
                || name.trim() != name
                || name.is_empty()
                || definitions.insert(name, node).is_some()
            {
                return Err(invalid("Invalid or duplicate CSL macro"));
            }
        }
    }
    measure(root, &definitions, &mut HashMap::new(), 0)?;
    Ok(doc)
}

// CSL 1.0 elements. Unknown attributes on these elements are preserved in the
// original XML, including when producing a personal copy.
fn known(name: &str) -> bool {
    const ELEMENTS: &str = "style info title title-short id link author contributor name email uri category field issn eissn issnl published updated rights summary locale style-options terms term single multiple date date-part macro citation bibliography sort key layout text number names name-part et-al substitute label group choose if else-if else";
    ELEMENTS.split_ascii_whitespace().any(|item| item == name)
}

#[derive(Clone, Copy)]
struct Budget {
    depth: usize,
    count: usize,
    bytes: usize,
}

// Account for every use of each macro, including sort keys and unused macros.
// Memoization keeps checks linear in source size even for expansion bombs.
fn measure<'a, 'i>(
    node: Node<'a, 'i>,
    definitions: &HashMap<&str, Node<'a, 'i>>,
    cache: &mut HashMap<roxmltree::NodeId, Option<Budget>>,
    depth: usize,
) -> Result<Budget> {
    if depth > 64 {
        return Err(invalid("CSL expansion depth exceeded"));
    }
    if let Some(value) = cache.get(&node.id()) {
        return value.ok_or_else(|| invalid("Recursive CSL macro"));
    }
    cache.insert(node.id(), None);
    let mut total = Budget {
        depth: 1,
        count: 1,
        bytes: node.attributes().map(|a| a.value().len()).sum(),
    };
    let call = node
        .attribute("macro")
        .map(|name| {
            definitions
                .get(name)
                .copied()
                .ok_or_else(|| invalid("Undefined CSL macro"))
        })
        .transpose()?;
    for child in node.children().filter(Node::is_element).chain(call) {
        let size = measure(child, definitions, cache, depth + 1)?;
        total.depth = total.depth.max(1 + size.depth);
        total.count += size.count;
        total.bytes += size.bytes;
        // APA 7 includes many mutually exclusive nested alternatives. Even
        // counting every branch it stays under 400k nodes and 6 MiB.
        if total.depth > 64 || total.count > 600_000 || total.bytes > 12 * 1024 * 1024 {
            return Err(invalid("CSL expansion budget exceeded"));
        }
    }
    cache.insert(node.id(), Some(total));
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_and_catalog_share_the_same_identity_rules() {
        assert!(valid_id("https://example.org/fiction"));
        assert!(!valid_id("urn:style name"));
        assert!(!valid_id(&"x".repeat(2049)));
        assert!(valid_locale("zh-Hant-TW"));
        assert!(!valid_locale("en--US"));
        assert!(!valid_locale("../ja-JP"));
    }

    fn style(macros: &str, layout: &str) -> String {
        format!(
            r#"<style xmlns="http://purl.org/net/xbiblio/csl" version="1.0" class="in-text"><info><title>Sample</title><id>urn:test</id></info>{macros}<citation><layout>{layout}</layout></citation><bibliography><layout><text variable="title"/></layout></bibliography></style>"#
        )
    }

    #[test]
    fn accepts_bundled_and_forward_references() -> Result<()> {
        for xml in crate::BUILTINS {
            validate(xml)?;
        }
        validate(&style(
            r#"<macro name="a"><text macro="b"/></macro><macro name="b"><text variable="title"/></macro>"#,
            r#"<text macro="a"/>"#,
        ))
    }

    #[test]
    fn rejects_entities_processing_instructions_and_nonstyles() {
        let valid = style("", r#"<text variable="title"/>"#);
        for xml in [
            valid.replace("http://purl.org/net/xbiblio/csl", "urn:foreign"),
            valid.replace("1.0", "9.0"),
            valid.replace("<title>", "<title><b>"),
            valid.replace("<info>", "<info><script/>"),
            format!("<!DOCTYPE style [<!ENTITY bad SYSTEM 'file:///untrusted'>]>{valid}"),
            format!("<?xml-stylesheet href='file:///untrusted'?>{valid}"),
            "<locale/>".into(),
        ] {
            assert!(validate(&xml).is_err(), "{xml}");
        }
    }

    #[test]
    fn rejects_undefined_recursive_duplicate_and_explosive_macros() {
        let call = r#"<text macro="a"/>"#;
        for macros in [
            "",
            r#"<macro name="a"><text macro="a"/></macro>"#,
            r#"<macro name="a"><text macro="b"/></macro><macro name="b"><text macro="a"/></macro>"#,
            r#"<macro name="a"/><macro name="a"/>"#,
        ] {
            assert!(validate(&style(macros, call)).is_err());
        }
        let mut macros = r#"<macro name="m0"><text value="x"/></macro>"#.to_owned();
        for n in 1..26 {
            let prev = n - 1;
            macros.push_str(&format!(
                r#"<macro name="m{n}"><text macro="m{prev}"/><text macro="m{prev}"/></macro>"#
            ));
        }
        assert!(validate(&style(&macros, r#"<text macro="m25"/>"#)).is_err());
    }

    #[test]
    fn rejects_oversize_and_excessive_nesting_before_deserialization() {
        let body = format!(
            r#"{}<text variable="title"/>{}"#,
            "<group>".repeat(200),
            "</group>".repeat(200)
        );
        assert!(validate(&style("", &body)).is_err());
        assert!(
            validate(&style(
                &" ".repeat(1024 * 1024 + 1),
                "<text variable='title'/>"
            ))
            .is_err()
        );
    }
}
