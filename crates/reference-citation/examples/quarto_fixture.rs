//! Generate the acceptance-test bibliography via the desktop exporter.

#[path = "../../../tests/fixtures/references.rs"]
mod references;

use reference_citation::quarto;
use reference_domain::{CitationKey, MetadataField, Reference, ReferenceId};
use references::{TestResult, fixtures};
use std::path::PathBuf;

fn main() -> TestResult {
    let mut args = std::env::args_os().skip(1);
    let path = PathBuf::from(args.next().ok_or("Missing destination")?);
    let (corrected, locators) = match args.next().as_deref().and_then(|arg| arg.to_str()) {
        Some("original") => (false, false),
        Some("corrected") => (true, false),
        Some("locators") => (false, true),
        _ => return Err("Expected original, corrected or locators".into()),
    };

    let format = match args.next() {
        Some(arg) => serde_json::from_value(serde_json::Value::String(
            arg.into_string().map_err(|_| "Invalid format")?,
        ))?,
        None => quarto::Format::CslJson,
    };

    let legacy = args.next().as_deref() == Some(std::ffi::OsStr::new("legacy"));
    let mut works = Vec::new();
    for (index, fixture) in fixtures()?.into_iter().enumerate() {
        let mut bibliography = fixture.bibliography();
        if corrected && fixture.id == "study2024a" {
            bibliography.title.push_str(" (Revised)");
        }
        if locators && matches!(fixture.id.as_str(), "study2024a" | "study2024b") {
            let mut add = |name: &str, value: &str| {
                bibliography.metadata.push(MetadataField {
                    name: name.into(),
                    value: value.into(),
                    author: None,
                });
            };
            add("article-number", "e12345");
            if fixture.id == "study2024b" {
                add("issue", "3");
                add("pages", "85-90");
            }
        }
        bibliography.metadata.push(MetadataField {
            name: "research-notes".into(),
            value: "PRIVATE-RESEARCH-NOTE".into(),
            author: None,
        });
        let key = if legacy && fixture.id == "study2024a" {
            "\u{5c71}\u{7530}2024".to_owned()
        } else {
            fixture.id
        };
        works.push(Reference {
            id: ReferenceId(i64::try_from(index)? + 1),
            citation_key: CitationKey::new(key).ok_or("Invalid key")?,
            bibliography,
        });
    }
    quarto::prepare_as(&works, format)?.save(&path)?;
    Ok(())
}
