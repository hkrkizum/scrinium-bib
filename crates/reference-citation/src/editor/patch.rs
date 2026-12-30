//! Offset-based edits on the original XML, without a serialize/parse cycle.

use super::options::unsupported;
use crate::Result;
use roxmltree::{Document, Node};
use std::ops::Range;

#[derive(Default)]
pub(super) struct Changes(Vec<(Range<usize>, String)>);

impl Changes {
    pub(super) fn replace(&mut self, range: Range<usize>, value: String) {
        self.0.push((range, value));
    }

    // Restore the original attribute position after a saved reset to "auto".
    pub(super) fn page_range(&mut self, root: Node<'_, '_>, template: Node<'_, '_>, value: &str) {
        let key = "page-range-format";
        if !value.is_empty()
            && !root.has_attribute(key)
            && let Some(original) = template.attribute_node(key)
            && let Some(previous) = template
                .attributes()
                .take_while(|a| a.range().end < original.range().start)
                .last()
            && let Some(anchor) = root.attribute_node(previous.name())
        {
            let pos = anchor.range().end;
            self.replace(pos..pos, format!(" {key}=\"{value}\""));
        } else {
            self.attribute(root, key, value);
        }
    }

    pub(super) fn attribute(&mut self, node: Node<'_, '_>, key: &str, text: &str) {
        let escape = || {
            text.replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
                .replace('"', "&quot;")
                .replace('\'', "&apos;")
        };
        if let Some(old) = node.attribute_node(key) {
            if old.value() == text {
                return;
            }
            if text.is_empty() {
                let mut range = old.range();
                if node.document().input_text()[..range.start].ends_with(' ') {
                    range.start -= 1;
                }
                self.replace(range, String::new());
            } else {
                self.replace(old.range_value(), escape());
            }
        } else if !text.is_empty() {
            let pos = node.range().start + 1 + node.tag_name().name().len();
            self.replace(pos..pos, format!(" {key}=\"{}\"", escape()));
        }
    }

    pub(super) fn finish(mut self, xml: &str) -> Result<String> {
        self.0.sort_by_key(|(range, _)| (range.start, range.end));
        let mut result = String::with_capacity(xml.len());
        let mut cursor = 0;
        for (range, replacement) in self.0 {
            result.push_str(xml.get(cursor..range.start).ok_or_else(unsupported)?);
            result.push_str(&replacement);
            cursor = range.end;
        }
        result.push_str(xml.get(cursor..).ok_or_else(unsupported)?);
        Ok(result)
    }
}

// This operates only on known templates. Removing a DOI branch lets a URL
// fallback run even on an item that has a DOI. Broad predicates such as APA's
// accessibility check are intentionally preserved.
pub(super) fn suppress(xml: &str, field: &str) -> Result<String> {
    const EMPTY: &str = r#"<text value=""/>"#;
    let doc = Document::parse(xml).map_err(|_| unsupported())?;
    let mut changes = Changes::default();
    let hidden = |n: Node<'_, '_>| {
        (n.has_tag_name("if") || n.has_tag_name("else-if"))
            && n.attribute("variable") == Some(field)
    };
    for choice in doc.descendants().filter(|n| n.has_tag_name("choose")) {
        if !choice.children().any(hidden) {
            continue;
        }
        let first = choice.children().find(|n| n.is_element() && !hidden(*n));
        match first {
            None => changes.replace(choice.range(), EMPTY.into()),
            Some(rest) if rest.has_tag_name("else") => {
                let contents = rest.children().map(|n| &xml[n.range()]).collect::<String>();
                changes.replace(choice.range(), format!("<group>{contents}</group>"));
            }
            Some(rest) => {
                for branch in choice.children().filter(|n| hidden(*n)) {
                    changes.replace(branch.range(), String::new());
                }
                if rest.has_tag_name("else-if") {
                    let text = xml[rest.range()].replacen("<else-if", "<if", 1);
                    let promoted = text
                        .strip_suffix("</else-if>")
                        .map(|s| format!("{s}</if>"))
                        .unwrap_or(text);
                    changes.replace(rest.range(), promoted);
                }
            }
        }
    }
    for text in doc
        .descendants()
        .filter(|n| n.has_tag_name("text") && n.attribute("variable") == Some(field))
    {
        if text.ancestors().any(hidden) {
            continue;
        }
        let parent = text.parent_element().ok_or_else(unsupported)?;
        // The NLM "available from" label and SIST access date must not
        // appear by themselves after their URL has been removed.
        let target = if field == "URL"
            && parent.has_tag_name("group")
            && parent
                .children()
                .any(|n| n.attribute("term") == Some("available at") || n.has_tag_name("group"))
        {
            parent
        } else {
            text
        };
        changes.replace(target.range(), EMPTY.into());
    }
    changes.finish(xml)
}
