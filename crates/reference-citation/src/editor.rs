//! Lossless edits to copies of the built-in CSL templates.

mod options;
mod patch;
mod template;

use self::options::unsupported;
pub use self::options::{Layout, Options};
use self::template::{Template, metadata};
use crate::{Error, Result, catalog, validation};
use roxmltree::Node;

/// Inspect one supported template or its personal copy.
pub fn inspect(xml: &str) -> Result<Options> {
    let doc = validation::document(xml)?;
    let (_, options) = checked(doc.root_element())?;
    Ok(options)
}

/// Apply edits to a personal copy while retaining its original XML metadata.
pub fn apply(xml: &str, options: &Options) -> Result<String> {
    let doc = validation::document(xml)?;
    let root = doc.root_element();
    let (template, current) = checked(root)?;
    let info = personal_metadata(root)?;
    options.check(&current)?;
    if options == &current {
        return Ok(xml.into());
    }
    // The original metadata, comments, language override and XML declaration
    // never pass through a serializer. The matching body is patched from the
    // immutable template, so removing an override restores its exact bytes.
    let mut changes = patch::Changes::default();
    changes.page_range(root, template.root()?, &options.page_range);
    changes.replace(info.range().end..root.range().end, template.body(options)?);
    let output = changes.finish(xml)?;
    validation::validate(&output)?;
    Ok(output)
}

fn personal_metadata<'a, 'i>(root: Node<'a, 'i>) -> Result<Node<'a, 'i>> {
    let info = metadata(root)?;
    let id = info
        .children()
        .find(|n| n.has_tag_name("id"))
        .and_then(|n| n.text())
        .ok_or_else(unsupported)?;
    if !catalog::is_personal_id(id) {
        return Err(Error::Invalid("Edit a personal copy of this style".into()));
    }
    Ok(info)
}

/// Return the verified APA formatting section. Custom type layouts change
/// the meaning of bibliography dates and must never be stripped for this check.
pub(crate) fn personal_apa_body(xml: &str) -> Option<std::ops::Range<usize>> {
    let doc = validation::document(xml).ok()?;
    let root = doc.root_element();
    let info = personal_metadata(root).ok()?;
    let (template, _) = checked(root).ok()?;
    (template == Template::Apa).then(|| info.range().end..root.range().end)
}

// Neither an id nor a template link proves compatibility. Reconstruct all
// formatting instructions from a known template and compare them verbatim.
fn checked(root: Node<'_, '_>) -> Result<(Template, Options)> {
    let template = Template::identify(root)?;
    let options = template.read(root)?;
    options.check(&template.read(template.root()?)?)?;
    let xml = root.document().input_text();
    let body = &xml[metadata(root)?.range().end..root.range().end];
    if body != template.body(&options)? {
        return Err(unsupported());
    }
    Ok((template, options))
}

#[cfg(test)]
mod tests;
