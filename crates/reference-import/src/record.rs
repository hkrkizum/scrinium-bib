//! Conversion helpers shared by the format adapters.
use reference_application::identifiers;
pub use reference_application::transfer::{Format, ImportedRecord, ParseError, Parser};
use reference_domain::{Author, MetadataField};

pub(crate) trait FieldsExt {
    fn warn(&mut self, warning: &str);
    fn attribute(&mut self, name: &str, value: &str, author: Option<usize>);
    fn field(&mut self, name: &str, value: &str);
    fn unmapped(&mut self, name: &str, value: &str);
    fn date(&mut self, value: &str);
    fn pmid(&mut self, value: &str);
    fn doi(&mut self, value: &str);
}

impl FieldsExt for ImportedRecord {
    fn warn(&mut self, warning: &str) {
        if !self.warnings.iter().any(|w| w == warning) {
            self.warnings.push(warning.into());
        }
    }

    fn attribute(&mut self, name: &str, value: &str, author: Option<usize>) {
        self.work.metadata.push(MetadataField {
            name: name.into(),
            value: value.into(),
            author,
        });
    }

    fn field(&mut self, name: &str, value: &str) {
        self.attribute(name, value, None);
    }

    fn unmapped(&mut self, name: &str, value: &str) {
        self.field(name, value);
        self.warn("Unmapped fields retained");
    }

    fn date(&mut self, value: &str) {
        let year = value.get(..4).and_then(|s| s.parse::<i32>().ok());
        if self.work.year.is_none() {
            self.work.year = year;
        }
        if year.is_none() {
            self.warn("Check publication date");
        }
        self.field("publication-date", value);
    }

    fn pmid(&mut self, value: &str) {
        if let Some(first) = &self.work.pmid {
            if identifiers::pmid(first) != identifiers::pmid(value) {
                self.field("pmid", value);
                self.warn("Conflicting PMIDs");
            }
        } else {
            self.work.pmid = Some(value.into());
        }
    }

    fn doi(&mut self, value: &str) {
        if let Some(first) = &self.work.doi {
            if identifiers::doi(first) != identifiers::doi(value) {
                self.field("doi", value);
                self.warn("Conflicting DOIs");
            }
        } else {
            self.work.doi = Some(value.into());
        }
    }
}

// Only an explicit comma supplies personal name boundaries.
pub(crate) fn person(value: &str) -> Author {
    let (family, given) = value.split_once(',').unwrap_or((value, ""));
    Author::Person {
        family: family.trim().into(),
        given: given.trim().into(),
    }
}
