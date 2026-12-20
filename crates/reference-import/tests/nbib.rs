mod common;
use common::values;
use reference_domain::{Author, ReferenceKind};
use reference_import::{Format, ParseError, parse};

#[test]
fn pubmed_sample_shape_preserves_repetitions_dates_and_author_links() -> Result<(), ParseError> {
    let mut source = String::from(
        "PMID- 000145\nDP  - 2021 Jan 1\nDEP - 20201120\nTI  - Original\n      title\nVI  - 534\nPG  - 610-616\nJT  - Full Journal\nTA  - Abbr J\nJID - 00125\nIS  - 1111-2222 (Electronic)\nIS  - 1111-3333 (Linking)\nAID - 10.5555/test [doi]\nLID - 10.5555/test [doi]\nAID - XYZ [pii]\nAB  - First\n      second.\nCI  - Rights\nCOIS- None\nSO  - Journal citation\n",
    );
    for i in 0..10 {
        source.push_str(&format!(
            "FAU - Test{i}, Alex\nAU  - Test{i} A\nAD  - Lab {i}\n      Street\n"
        ));
    }
    source.push_str("AD  - Lab B\nAUID- ORCID: 0000-0000-0000-0000\n");
    for (tag, count) in [("PHST", 5), ("PT", 2), ("MH", 22), ("OT", 5), ("RN", 7)] {
        for i in 0..count {
            source.push_str(&format!("{tag:<4}- *Topic/{i}\n"));
        }
    }
    let rows = parse(Format::Nbib, source.as_bytes())?;
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row.raw, source);
    assert_eq!(row.source_id.as_deref(), Some("000145"));
    assert_eq!(row.work.pmid, row.source_id);
    assert_eq!(row.work.year, Some(2021));
    assert_eq!(row.work.title, "Original title");
    assert_eq!(row.work.kind, ReferenceKind::JournalArticle);
    assert_eq!(row.work.container_title.as_deref(), Some("Full Journal"));
    assert_eq!(row.work.abstract_text.as_deref(), Some("First second."));
    assert_eq!(row.work.doi.as_deref(), Some("10.5555/test"));
    assert_eq!(row.work.authors.len(), 10);
    assert_eq!(
        row.work.authors[1],
        Author::Person {
            family: "Test1".into(),
            given: "Alex".into()
        }
    );
    for (name, count) in [
        ("publication-history", 5),
        ("publication-type", 2),
        ("mesh", 22),
        ("keyword", 5),
        ("substance", 7),
        ("issn", 2),
        ("affiliation", 11),
        ("author-abbreviation", 10),
    ] {
        assert_eq!(values(row, name).len(), count, "{name}");
    }
    for (name, value) in [
        ("publication-date", "2021 Jan 1"),
        ("epub-date", "20201120"),
        ("journal-abbreviation", "Abbr J"),
        ("nlm-id", "00125"),
        ("volume", "534"),
        ("pages", "610-616"),
        ("pii", "XYZ"),
        ("copyright", "Rights"),
        ("conflict-of-interest", "None"),
        ("citation", "Journal citation"),
    ] {
        assert_eq!(values(row, name), [value]);
    }
    assert_eq!(values(row, "mesh")[0], "*Topic/0");
    assert_eq!(values(row, "issn")[1], "1111-3333 (Linking)");
    assert!(
        row.work
            .metadata
            .iter()
            .any(|f| f.name == "affiliation" && f.value == "Lab 1 Street" && f.author == Some(1))
    );
    assert!(
        row.work
            .metadata
            .iter()
            .any(|f| f.name == "orcid" && f.author == Some(9))
    );
    Ok(())
}

#[test]
fn adjacent_records_keep_unknown_tags_unassigned_affiliations_and_partial_rows()
-> Result<(), ParseError> {
    let input = "\u{feff}PMID- 1\r\nTI  - A\r\nAD  - Unknown\r\nAU  - Lee A\r\nCN  - Test group\r\nCOI - No\r\nXX  - ABC\r\nXX  - DEF\r\nPMID- 2\r\n";
    let rows = parse(Format::Nbib, input.as_bytes())?;
    assert_eq!(rows.len(), 2);
    assert!(rows[0].raw.contains("\r\n"));
    assert_eq!(values(&rows[0], "XX"), ["ABC", "DEF"]);
    assert_eq!(values(&rows[0], "conflict-of-interest"), ["No"]);
    assert_eq!(
        rows[0].work.authors[1],
        Author::Organization("Test group".into())
    );
    assert!(
        rows[0]
            .work
            .metadata
            .iter()
            .any(|f| f.name == "affiliation" && f.author.is_none())
    );
    assert!(!rows[0].warnings.is_empty());
    assert!(rows[1].work.title.is_empty());
    assert!(!rows[1].warnings.is_empty());
    Ok(())
}

#[test]
fn unreadable_files_fail_without_repeating_their_contents() {
    assert_eq!(parse(Format::Nbib, b" \n"), Err(ParseError::Empty));
    assert_eq!(
        parse(Format::Nbib, b"TI  - \xff"),
        Err(ParseError::InvalidEncoding)
    );
    for bytes in [
        "      orphan",
        "confidential",
        "PMID- 1\nTI  - A\0",
        "TY  - JOUR\nER  -",
    ] {
        assert_eq!(
            parse(Format::Nbib, bytes.as_bytes()),
            Err(ParseError::Malformed)
        );
    }
}
