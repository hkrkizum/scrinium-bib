//! Public bibliography data must not include recognized access credentials.
use reference_citation::quarto::{Format, prepare_as};
use reference_domain::{
    Author, Bibliography, CitationKey, MetadataField, Reference, ReferenceId, ReferenceKind,
};

#[test]
fn credentials_are_omitted_and_reported_without_removing_public_query_fields()
-> Result<(), Box<dyn std::error::Error>> {
    let mut reference = Reference {
        id: ReferenceId(1),
        citation_key: CitationKey::new("alpha").ok_or("test key")?,
        bibliography: Bibliography {
            title: "Study".into(),
            kind: ReferenceKind::JournalArticle,
            authors: vec![Author::Organization("Consortium".into())],
            year: Some(2024),
            container_title: Some("Journal".into()),
            pmid: None,
            abstract_text: None,
            doi: Some("10.1111/valid".into()),
            metadata: Vec::new(),
        },
    };
    let url = |value: &str| MetadataField {
        name: "url".into(),
        value: value.into(),
        author: None,
    };
    for format in [Format::CslJson, Format::BibTex, Format::BibLaTex] {
        for private in [
            "https://doi.org/10.1111/valid?token=PRIVATE",
            "https://example.org/paper#access_token=PRIVATE",
            "https://example.org/paper?id=1&API%5Fkey=PRIVATE",
            "https://example.org/paper?X-Amz-Signature=PRIVATE",
        ] {
            reference.bibliography.metadata =
                vec![url(private), url("https://journal.example/article?issue=2")];
            let export = prepare_as(std::slice::from_ref(&reference), format)?;
            assert!(!export.content().contains("PRIVATE"));
            assert!(export.content().contains("10.1111/valid"));
            assert!(export.content().contains("article?issue=2"));
            assert!(
                export
                    .warnings()
                    .iter()
                    .any(|w| w.message == "Private URL omitted")
            );
            assert_eq!(reference.bibliography.metadata[0].value, private);
        }
    }
    reference.bibliography.metadata.clear();
    reference.bibliography.doi = Some("https://doi.org/10.1111/study?token=PRIVATE".into());
    let export = prepare_as(&[reference], Format::CslJson)?;
    assert!(!export.content().contains("PRIVATE"));
    Ok(())
}

#[test]
fn public_resolver_query_is_not_part_of_a_doi() -> Result<(), Box<dyn std::error::Error>> {
    let reference = Reference {
        id: ReferenceId(1),
        citation_key: CitationKey::new("alpha").ok_or("key")?,
        bibliography: Bibliography {
            title: "Paper".into(),
            kind: ReferenceKind::JournalArticle,
            authors: vec![],
            year: Some(2024),
            container_title: None,
            doi: Some("https://doi.org/10.1111/Study?source=journal#page".into()),
            pmid: Some("PMID: \u{ff10}123".into()),
            abstract_text: None,
            metadata: vec![],
        },
    };
    let export = prepare_as(&[reference], Format::CslJson)?;
    let json: serde_json::Value = serde_json::from_str(export.content())?;
    assert_eq!(json[0]["DOI"], "10.1111/Study");
    assert_eq!(json[0]["PMID"], "0123");
    Ok(())
}
