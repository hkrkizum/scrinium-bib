//! Shared synthetic library for isolated manuscript tests.
use reference_storage::SqliteStore;
use std::path::Path;

pub(super) fn seed(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    use reference_application::Library;
    use reference_domain::{Author, Bibliography, ReferenceKind};
    std::fs::File::create_new(path)?;
    let mut library = Library::new(SqliteStore::open(path)?);
    for key in ["Alpha", "Beta"] {
        library.register(
            key,
            &Bibliography {
                kind: ReferenceKind::JournalArticle,
                title: format!("{key} sample"),
                authors: vec![Author::Person {
                    family: "Vale".into(),
                    given: "Theo".into(),
                }],
                year: Some(2024),
                container_title: Some("Sample Journal".into()),
                abstract_text: None,
                doi: None,
                pmid: None,
                metadata: vec![],
            },
        )?;
    }
    Ok(())
}
