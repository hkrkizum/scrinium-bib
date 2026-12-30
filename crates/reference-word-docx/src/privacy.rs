//! Read-only submission checks. No property values leave this module.
use crate::{Document, Result, package};
use roxmltree::Node;
use std::collections::BTreeSet;

const DC: &str = "http://purl.org/dc/elements/1.1/";
const CORE: &str = "http://schemas.openxmlformats.org/package/2006/metadata/core-properties";
const APP: &str = "http://schemas.openxmlformats.org/officeDocument/2006/extended-properties";
const CUSTOM: &str = "http://schemas.openxmlformats.org/officeDocument/2006/custom-properties";
const META: &str = "urn:oasis:names:tc:opendocument:xmlns:meta:1.0";

/// Presence of a potentially identifying property in the input package.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PrivacyField {
    /// Original author.
    Creator,
    /// Last recorded editor.
    LastEditor,
    /// Organization recorded in an application or custom property.
    Company,
    /// Manager recorded by Office.
    Manager,
    /// Other user-defined metadata.
    CustomProperty,
    /// A cached document preview, distinct from an image in the body.
    Thumbnail,
}

impl Document {
    /// Check conventional DOCX or ODT metadata paths in this validated snapshot.
    /// An empty result does not prove the absence of personal information.
    pub fn privacy_fields(&self) -> Result<Vec<PrivacyField>> {
        let mut fields = BTreeSet::new();
        let odt = self.is_odt();
        for name in self.parts.keys() {
            let lower = name.to_ascii_lowercase();
            match (odt, lower.as_str()) {
                (true, "meta.xml")
                | (false, "docprops/core.xml" | "docprops/app.xml" | "docprops/custom.xml") => {
                    let xml = package::parse(package::text(&self.parts, name)?)?;
                    let properties = if odt {
                        xml.root_element().children().find(|child| {
                            child.has_tag_name((
                                "urn:oasis:names:tc:opendocument:xmlns:office:1.0",
                                "meta",
                            ))
                        })
                    } else {
                        Some(xml.root_element())
                    };
                    if let Some(properties) = properties {
                        fields.extend(properties.children().filter_map(|node| property(node, odt)));
                    }
                }
                (true, "thumbnails/thumbnail.png") => {
                    fields.insert(PrivacyField::Thumbnail);
                }
                (false, path) if path.starts_with("docprops/thumbnail.") => {
                    fields.insert(PrivacyField::Thumbnail);
                }
                _ => {}
            }
        }
        Ok(fields.into_iter().collect())
    }
}

fn property(node: Node<'_, '_>, odt: bool) -> Option<PrivacyField> {
    use self::PrivacyField::*;
    if !node.is_element()
        || !node.descendants().any(|child| {
            child.is_text() && child.text().is_some_and(|text| !text.trim().is_empty())
        })
    {
        return None;
    }
    let tag = node.tag_name();
    let custom = match (odt, tag.namespace()?, tag.name()) {
        (false, DC, "creator") | (true, META, "initial-creator") => return Some(Creator),
        (false, CORE, "lastModifiedBy") | (true, DC, "creator") => return Some(LastEditor),
        (false, APP, "Company") => return Some(Company),
        (false, APP, "Manager") => return Some(Manager),
        (false, CUSTOM, "property") => node.attribute("name"),
        (true, META, "user-defined") => node.attribute((META, "name")),
        _ => return None,
    };
    if custom.is_some_and(|name| name.eq_ignore_ascii_case("Company")) {
        Some(Company)
    } else {
        Some(CustomProperty)
    }
}
