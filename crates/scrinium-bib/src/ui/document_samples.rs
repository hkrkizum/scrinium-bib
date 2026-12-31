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

/// The two public IDs issued to the sample records in this library.
#[cfg(test)]
pub(super) fn keys(path: &Path) -> Result<[String; 2], Box<dyn std::error::Error>> {
    use reference_domain::ReferenceId;
    let samples = SqliteStore::read_selection(path, &[ReferenceId(1), ReferenceId(2)])?;
    let [alpha, beta] = samples.as_slice() else {
        return Err("missing document samples".into());
    };
    Ok([
        alpha.citation_key.public_id().ok_or("alpha ID")?.into(),
        beta.citation_key.public_id().ok_or("beta ID")?.into(),
    ])
}
