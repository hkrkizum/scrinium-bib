//! Type-specific reference lists expressed as standard CSL choose branches.
//! A reversible annotation allows re-editing without serializing other macros.
use crate::{Error, Result, catalog::is_personal_id, editor, validation};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::ops::Range;

/// CSL types the native bibliography adapter can produce.
pub const TYPES: &[&str] = &[
    "article-journal",
    "article-newspaper",
    "book",
    "chapter",
    "paper-conference",
    "thesis",
    "report",
    "webpage",
    "article",
    "manuscript",
    "software",
    "patent",
    "legal_case",
    "entry-encyclopedia",
    "post-weblog",
    "post",
    "motion_picture",
    "graphic",
    "document",
    "song",
];
/// The editor can access only public variables used by the renderer.
pub const FIELDS: &[&str] = &[
    "author",
    "editor",
    "translator",
    "issued",
    "title",
    "container-title",
    "volume",
    "issue",
    "page",
    "publisher",
    "publisher-place",
    "DOI",
    "URL",
    "accessed",
    "edition",
    "ISBN",
    "ISSN",
    "number",
    "genre",
];

/// An ordered field with affixes that disappear when its value is empty.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Slot {
    /// One of the supported CSL variable names.
    pub field: String,
    /// Literal text before a nonempty value.
    pub prefix: String,
    /// Literal text after a nonempty value.
    pub suffix: String,
}

/// Missing types keep the original bibliography template.
pub type Layouts = BTreeMap<String, Vec<Slot>>;

const MARK: &str = "<!--scrinium-layout-v1:";
const END: &str = "</else></choose>";
fn invalid() -> Error {
    Error::Invalid("Invalid or externally modified reference layout".into())
}

/// Reject empty branches, invalid variables and unbounded literal strings.
pub fn validate(layouts: &Layouts) -> Result<()> {
    for (kind, slots) in layouts {
        let mut used = HashSet::new();
        if !TYPES.contains(&kind.as_str()) || slots.is_empty() || slots.len() > FIELDS.len() {
            return Err(invalid());
        }
        for slot in slots {
            if !FIELDS.contains(&slot.field.as_str())
                || !used.insert(&slot.field)
                || [&slot.prefix, &slot.suffix]
                    .iter()
                    .any(|s| s.chars().count() > 64 || s.contains(char::is_control))
            {
                return Err(invalid());
            }
        }
    }
    Ok(())
}

fn element(slot: &Slot, short_journal: bool, explicit_year: bool) -> String {
    let field = &slot.field;
    let escape = |value: &str| {
        value
            .replace('&', "&amp;")
            .replace('"', "&quot;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    };
    let affixes = format!(
        r#"prefix="{}" suffix="{}""#,
        escape(&slot.prefix),
        escape(&slot.suffix)
    );
    let attrs = format!(r#"variable="{field}" {affixes}"#);
    match field.as_str() {
        "author" | "editor" | "translator" => format!(r#"<names {attrs}><name/></names>"#),
        // Only a temporary rendering copy needs an explicit suffix. Keep
        // saved layouts byte-compatible with the original editor format.
        "issued" if explicit_year => format!(
            r#"<group {affixes}><date variable="issued"><date-part name="year"/></date><text variable="year-suffix"/></group>"#
        ),
        "issued" | "accessed" => format!(r#"<date {attrs}><date-part name="year"/></date>"#),
        "container-title" if short_journal => format!(r#"<text {attrs} form="short"/>"#),
        _ => format!("<text {attrs}/>"),
    }
}

fn opening(layouts: &Layouts, base: &str, explicit_year: bool) -> Result<String> {
    validate(layouts)?;
    let options = editor::inspect(base)?;
    // Keep disabled slots in the annotation so restoring a switch also
    // restores the original field position and its conditional punctuation.
    let bytes = serde_json::to_vec(layouts).map_err(|_| invalid())?;
    // Hex preserves literal '--', '<' and Unicode in an XML comment.
    let mut data = String::with_capacity(bytes.len() * 2);
    const DIGITS: &[u8] = b"0123456789abcdef";
    for byte in bytes {
        data.push(char::from(DIGITS[(byte >> 4) as usize]));
        data.push(char::from(DIGITS[(byte & 15) as usize]));
    }
    let mut xml = format!("{MARK}{data}--><choose>");
    for (i, (kind, slots)) in layouts.iter().enumerate() {
        let tag = if i == 0 { "if" } else { "else-if" };
        xml.push_str(&format!(r#"<{tag} type="{kind}">"#));
        let start = xml.len();
        for slot in slots {
            match slot.field.as_str() {
                "DOI" if options.doi == Some(false) => continue,
                "URL" if options.url == Some(false) => continue,
                _ => (),
            }
            xml.push_str(&element(
                slot,
                kind == "article-journal" && options.journal_short,
                explicit_year,
            ));
        }
        if xml.len() == start {
            return Err(Error::Invalid(format!(
                "Only disabled fields in layout for {kind}"
            )));
        }
        xml.push_str(&format!("</{tag}>"));
    }
    Ok(xml)
}

fn body(xml: &str) -> Result<Range<usize>> {
    let doc = validation::document(xml)?;
    let root = doc.root_element();
    fn child<'a, 'b>(node: roxmltree::Node<'a, 'b>, name: &str) -> Result<roxmltree::Node<'a, 'b>> {
        node.children()
            .find(|n| n.has_tag_name(name))
            .ok_or_else(invalid)
    }
    let id = child(child(root, "info")?, "id")?
        .text()
        .ok_or_else(invalid)?;
    if !is_personal_id(id.trim()) {
        return Err(invalid());
    }
    let node = child(child(root, "bibliography")?, "layout")?;
    // Leave numeric labels in the original first column for every type.
    let start = match node.children().find(roxmltree::Node::is_element) {
        Some(label) if label.attribute("variable") == Some("citation-number") => label.range().end,
        _ => node.first_child().ok_or_else(invalid)?.range().start,
    };
    let end = node.last_child().ok_or_else(invalid)?.range().end;
    Ok(start..end)
}

/// Recover the base style only when all generated rules still match the annotation.
/// Manual edits to generated branches are treated as read-only.
pub fn split(xml: &str) -> Result<(String, Layouts)> {
    let span = body(xml)?;
    let content = &xml[span.clone()];
    if !xml.contains(MARK) {
        return Ok((xml.into(), Layouts::new()));
    }
    let encoded = content
        .strip_prefix(MARK)
        .and_then(|s| s.split_once("-->"))
        .map(|p| p.0)
        .ok_or_else(invalid)?;
    if !encoded.is_ascii() || encoded.len() % 2 != 0 {
        return Err(invalid());
    }
    let bytes: Vec<u8> = (0..encoded.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&encoded[i..i + 2], 16).map_err(|_| invalid()))
        .collect::<Result<_>>()?;
    let layouts: Layouts = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
    // Only the fallback wraps the original CSL. Generated slots are leaves
    // with escaped affixes, so the first literal <else> marks this boundary.
    let (prefix, original) = content
        .strip_suffix(END)
        .and_then(|s| s.split_once("<else>"))
        .ok_or_else(invalid)?;
    if original.contains(MARK) || layouts.is_empty() {
        return Err(invalid());
    }
    let mut base = xml.to_owned();
    base.replace_range(span, original);
    if prefix != opening(&layouts, &base, false)? {
        return Err(invalid());
    }
    Ok((base, layouts))
}

/// Wrap only the original bibliography children. All other XML survives byte-for-byte.
pub fn apply(xml: &str, layouts: &Layouts) -> Result<String> {
    let (base, _) = split(xml)?;
    wrap(base, layouts, false)
}

/// Wrap a verified base style, optionally marking where APA suffixes belong.
pub(crate) fn wrap(mut base: String, layouts: &Layouts, explicit_year: bool) -> Result<String> {
    if layouts.is_empty() {
        return Ok(base);
    }
    let span = body(&base)?;
    let replacement = format!(
        "{}<else>{}{END}",
        opening(layouts, &base, explicit_year)?,
        &base[span.clone()]
    );
    base.replace_range(span, &replacement);
    validation::validate(&base)?;
    Ok(base)
}
