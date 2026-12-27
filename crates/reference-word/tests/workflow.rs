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

use reference_word::Blocked;
use reference_word::xml::{parse_source, resolve_history};

#[test]
fn native_xml_round_trips_with_word_reordering_and_detects_manual_edits() -> Result<(), &'static str>
{
    let work = work()?;
    let xml = work.source_xml("SCR17", None).map_err(|_| "encode")?;
    assert!(xml.contains("A &lt; B &amp; C"));
    assert!(xml.contains("<b:Person><b:Last>River</b:Last>"));
    assert!(!xml.contains("private"));
    let xml = xml.replace("<b:Title>", "<b:LCID>1033</b:LCID><b:Title>");
    let parsed = parse_source(&xml).map_err(|_| "decode")?;
    assert_eq!(parsed.tag, "SCR17");
    assert_eq!(parsed.managed, Some(work.record()));
    assert_eq!(parsed.fingerprint, work.record().fingerprint);
    let edited = parse_source(&xml.replace("Review", "Updated")).map_err(|_| "edit")?;
    assert_ne!(edited.fingerprint, parsed.fingerprint);
    assert!(parse_source(&xml.replace("<b:Title>", "<b:Title>x</b:Title><b:Title>")).is_err());
    assert!(parse_source(&xml.replace(">SCR17<", ">SCR18<")).is_err());
    assert!(work.source_xml("X\"/>", None).is_err());
    assert!(parse_source("<Source><Tag>bogus</Tag></Source>").is_err());
    Ok(())
}

#[test]
fn corrected_source_only_supersedes_uncited_matching_previous_version() -> Result<(), &'static str>
{
    let old = work()?;
    let mut new = sample()?;
    new.bibliography.title = "Corrected".into();
    let new = Work::new(&"a".repeat(32), &new)?;
    let all = vec![
        old.source_xml("SCR17", None).map_err(|_| "old")?,
        new.source_xml("SCR17_2", Some("SCR17"))
            .map_err(|_| "new")?,
    ];
    let mut list = all
        .iter()
        .map(|s| parse_source(s))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "read")?;
    assert_eq!(
        resolve_history(&mut list, &all, &[(5, "SCR17".into())]),
        Err(Blocked::SourceChanged)
    );
    resolve_history(&mut list, &all, &[(5, "SCR17_2".into())]).map_err(|_| "supersede")?;
    assert!(list[0].managed.is_none());
    assert_eq!(list[1].managed, Some(new.record()));
    Ok(())
}
