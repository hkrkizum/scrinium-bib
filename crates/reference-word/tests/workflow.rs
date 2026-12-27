use reference_domain::{
    Author, Bibliography, CitationKey, MetadataField, Reference, ReferenceId, ReferenceKind,
};
use reference_word::protocol::{Choice, Mode, Request, Work};

fn sample() -> Result<Reference, &'static str> {
    Ok(Reference {
        id: ReferenceId(17),
        citation_key: CitationKey::new("private-key").ok_or("key")?,
        bibliography: Bibliography {
            kind: ReferenceKind::JournalArticle,
            title: "A < B & C".into(),
            authors: vec![Author::Person {
                family: "River".into(),
                given: "Ana".into(),
            }],
            year: Some(2025),
            container_title: Some("Review".into()),
            doi: Some("10.1111/test".into()),
            pmid: None,
            abstract_text: Some("private-abstract".into()),
            metadata: [
                "volume",
                "notes",
                "research-notes",
                "url",
                "custom",
                "affiliation",
            ]
            .into_iter()
            .map(|name| MetadataField {
                name: name.into(),
                value: if name == "volume" {
                    "11".into()
                } else {
                    "private-field".into()
                },
                author: None,
            })
            .collect(),
        },
    })
}

fn work() -> Result<Work, &'static str> {
    Work::new(&"a".repeat(32), &sample()?)
}

#[test]
fn roundtrip_only_public_metadata_and_reject_stale_or_malformed_answers() -> Result<(), &'static str>
{
    let req = Request::new(9, Mode::Insert, "abc.docx", 83)?;
    let copy = Request::decode(&req.encode()?)?;
    assert_eq!(copy.document(), "abc.docx");
    assert_eq!(copy.position(), 83);
    let answer = Choice::Selected(work()?);
    let bytes = copy.answer(&answer)?;
    let payload = std::str::from_utf8(&bytes).map_err(|_| "utf8")?;
    assert!(!payload.contains("private"));
    assert!(payload.contains("Review"));
    assert_eq!(req.accept(&bytes)?, answer);
    assert!(
        Request::new(10, Mode::Insert, "abc.docx", 83)?
            .accept(&bytes)
            .is_err()
    );
    assert!(
        Request::new(9, Mode::Correct, "abc.docx", 83)?
            .accept(&bytes)
            .is_err()
    );
    assert!(req.accept(&bytes[..bytes.len() - 1]).is_err());
    assert!(req.accept(&vec![0; 131073]).is_err());
    assert!(Request::decode(br#"{"version":9,"id":1}"#).is_err());
    assert!(Request::new(0, Mode::Insert, "x", 5).is_err());
    assert!(Request::new(1, Mode::Insert, "x\ny", 5).is_err());
    assert!(
        req.accept(payload.replace("JournalArticle", "<hack>").as_bytes())
            .is_err()
    );
    assert_eq!(
        req.accept(&req.answer(&Choice::Cancelled)?)?,
        Choice::Cancelled
    );
    Ok(())
}

#[test]
fn invalid_library_and_impossible_names_do_not_cross_the_process_boundary()
-> Result<(), &'static str> {
    let mut reference = sample()?;
    assert!(Work::new("C:/id", &reference).is_err());
    reference.bibliography.title = "a\u{1}b".into();
    assert!(Work::new(&"b".repeat(32), &reference).is_err());
    Ok(())
}
