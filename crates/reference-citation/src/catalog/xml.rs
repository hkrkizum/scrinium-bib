//! Parse and patch the original XML. Re-serializing through the processor
//! would discard comments and settings that it does not understand.

use std::{ops::Range, thread};

use hayagriva::citationberg::Style;
use roxmltree::Node;

use super::model::{Resolved, StyleInfo, digest, invalid};
use crate::{Result, validation};

fn metadata<'a, 'i>(style: Node<'a, 'i>) -> Result<Node<'a, 'i>> {
    let mut nodes = style.children().filter(|n| n.has_tag_name("info"));
    let info = nodes.next().ok_or_else(|| invalid("Missing CSL info"))?;
    if nodes.next().is_some() {
        return Err(invalid("Duplicate CSL info"));
    }
    Ok(info)
}

fn field(info: Node<'_, '_>, name: &str) -> Option<String> {
    info.children()
        .find(|n| n.has_tag_name(name))
        .and_then(|n| n.text())
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
}

pub(super) fn parse(xml: &str, builtin: bool) -> Result<StyleInfo> {
    let doc = validation::document(xml)?;
    let root = doc.root_element();
    let info = metadata(root)?;
    let id = field(info, "id")
        .filter(|s| validation::valid_id(s))
        .ok_or_else(|| invalid("Invalid CSL id"))?;
    let title = field(info, "title").ok_or_else(|| invalid("Missing CSL title"))?;
    let mut fields = Vec::new();
    let mut issn = Vec::new();
    let mut format = None;
    let mut parent = None;
    for child in info.children().filter(Node::is_element) {
        match child.tag_name().name() {
            "category" => {
                if let Some(s) = child.attribute("field") {
                    fields.push(s.to_owned());
                }
                if let Some(s) = child.attribute("citation-format") {
                    format = Some(s.to_owned());
                }
            }
            "issn" | "eissn" | "issnl" => {
                if let Some(s) = child.text() {
                    issn.push(s.trim().to_owned());
                }
            }
            "link" if child.attribute("rel") == Some("independent-parent") => {
                let href = child
                    .attribute("href")
                    .filter(|s| validation::valid_id(s))
                    .ok_or_else(|| invalid("Invalid parent link"))?;
                if parent.replace(href.to_owned()).is_some() {
                    return Err(invalid("Multiple CSL parents"));
                }
            }
            _ => (),
        }
    }
    if parent.is_some()
        && root
            .children()
            .filter(Node::is_element)
            .any(|n| !n.has_tag_name("info"))
    {
        return Err(invalid(
            "A dependent style cannot contain formatting instructions",
        ));
    }
    // Keep processor recursion off a small UI or test stack. A decoder panic
    // in a dependency must not publish an unvalidated revision.
    thread::scope(|scope| -> Result<()> {
        thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn_scoped(scope, || {
                let style = Style::from_xml(xml)
                    .map_err(|_| invalid(format!("Unsupported CSL: {title}")))?;
                if style.info().id != id {
                    return Err(invalid("Ambiguous CSL identity"));
                }
                match &style {
                    Style::Independent(s) if parent.is_none() && s.bibliography.is_some() => Ok(()),
                    Style::Dependent(s)
                        if parent.as_deref() == Some(s.parent_link.href.as_str()) =>
                    {
                        Ok(())
                    }
                    _ => Err(invalid(
                        "Expected citation and bibliography layouts or a single parent",
                    )),
                }
            })?
            .join()
            .map_err(|_| invalid("CSL decoder failed"))?
    })?;
    Ok(StyleInfo {
        id,
        title,
        short: field(info, "title-short"),
        updated: field(info, "updated"),
        parent,
        format,
        fields,
        issn,
        locale: root.attribute("default-locale").map(str::to_owned),
        revision: digest(xml),
        builtin,
    })
}

pub(super) fn with_locale(mut xml: String, locale: Option<&str>) -> Result<String> {
    let Some(tag) = locale else {
        return Ok(xml);
    };
    if !validation::valid_locale(tag) {
        return Err(invalid("Invalid override locale"));
    }
    let doc = validation::document(&xml)?;
    let root = doc.root_element();
    if let Some(attr) = root.attribute_node("default-locale") {
        xml.replace_range(attr.range_value(), tag);
    } else {
        let start = root
            .attributes()
            .next()
            .ok_or_else(|| invalid("Missing CSL version"))?
            .range()
            .start;
        xml.insert_str(start, &format!("default-locale=\"{tag}\" "));
    }
    Ok(xml)
}

fn escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub(super) fn duplicate(source: &Resolved, title: &str, new_id: &str) -> Result<String> {
    let doc = validation::document(&source.xml)?;
    let info = metadata(doc.root_element())?;
    let mut patches: Vec<(Range<usize>, String)> = Vec::new();
    let mut links = format!(
        r#"<link href="{new_id}" rel="self"/><link href="{}" rel="template"/>"#,
        escape(&source.info.id)
    );
    if let Some(parent) = &source.info.parent {
        links.push_str(&format!(
            r#"<link href="{}" rel="template"/>"#,
            escape(parent)
        ));
    }
    for item in info.children().filter(Node::is_element) {
        let edit = match item.tag_name().name() {
            "title" => format!("<title>{}</title>", escape(title)),
            "title-short" => format!("<title-short>{}</title-short>", escape(title)),
            "id" => format!(
                "<id>{new_id}</id><!-- Personal adaptation made with Scrinium Bib. -->{links}"
            ),
            "link" if item.attribute("rel") == Some("self") => String::new(),
            _ => continue,
        };
        patches.push((item.range(), edit));
    }
    let mut copy = source.xml.clone();
    for (range, edit) in patches.into_iter().rev() {
        copy.replace_range(range, &edit);
    }
    Ok(copy)
}
