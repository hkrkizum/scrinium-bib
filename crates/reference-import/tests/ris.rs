mod common;
use common::values;
use reference_domain::{Author, ReferenceKind};
use reference_import::{Format, ParseError, parse};

#[test]
fn repeated_tags_mixed_spacing_and_continuations_are_kept() -> Result<(), ParseError> {
    let first = "TY - JOUR\r\nID - abc\r\nT1  - Trial\r\nAU  - Doe, Jane\r\nA1 - Smith, Pat\r\nPY  - 2022/03/02\r\nJO - Journal\r\nAB  - One\r\n      two\r\nmore words\r\nKW - first\r\nKW - second\r\nSP - 13\r\nEP - 25\r\nL1  - internal-pdf://one.pdf\r\nL1 - ../test.pdf\r\nUR - https://example.org/info\r\nER  -\r\n";
    let second =
        "TY  - CHAP\nTI  - Part\nT2  - Book\nA2 - Example, Jo\nAN - 001\nC1 - Private\nER -";
    let input = format!("{first}\r\n{second}");
    let rows = parse(Format::Ris, input.as_bytes())?;
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].raw, first);
    assert_eq!(rows[0].source_id.as_deref(), Some("abc"));
    assert_eq!(rows[0].work.kind, ReferenceKind::JournalArticle);
    assert_eq!(
        rows[0].work.authors[1],
        Author::Person {
            family: "Smith".into(),
            given: "Pat".into()
        }
    );
    assert_eq!(
        rows[0].work.abstract_text.as_deref(),
        Some("One two more words")
    );
    assert_eq!(rows[0].work.year, Some(2022));
    assert_eq!(
        rows[0].attachments,
        ["internal-pdf://one.pdf", "../test.pdf"]
    );
    assert_eq!(values(&rows[0], "keyword"), ["first", "second"]);
    assert_eq!(values(&rows[0], "pages"), ["13-25"]);
    assert_eq!(rows[1].source_id, None);
    assert_eq!(rows[1].work.kind, ReferenceKind::Chapter);
    assert_eq!(rows[1].work.container_title.as_deref(), Some("Book"));
    assert_eq!(rows[1].work.pmid, None);
    assert_eq!(values(&rows[1], "C1"), ["Private"]);
    assert_eq!(values(&rows[1], "editor"), ["Example, Jo"]);
    Ok(())
}

#[test]
fn unknown_type_and_missing_end_marker_are_flagged_without_guessing() -> Result<(), ParseError> {
    let rows = parse(
        Format::Ris,
        b"TY  - NEW\nTI - Study\nTY  - CPAPER\nTI - Abstract\nER  -",
    )?;
    assert_eq!(values(&rows[0], "source-type"), ["NEW"]);
    assert_eq!(rows[0].work.kind, ReferenceKind::Other);
    assert!(rows[0].warnings.len() >= 2);
    assert_eq!(rows[1].work.kind, ReferenceKind::ConferencePaper);
    assert_eq!(
        parse(Format::Ris, b"TI - Test\nER  -"),
        Err(ParseError::Malformed)
    );
    Ok(())
}

#[test]
fn hyphenated_terms_continue_an_abstract_without_opening_or_ending_tags() -> Result<(), ParseError>
{
    let first = "TY  - JOUR\nTI  - Study\nAB  - Change in\nIL-6 levels\nER-positive disease\nTNF-alpha\nKW - marker\nER  -\n";
    let input = format!("{first}TY - BOOK\nTI - Second\nER -");
    let rows = parse(Format::Ris, input.as_bytes())?;
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].raw, first);
    assert_eq!(
        rows[0].work.abstract_text.as_deref(),
        Some("Change in IL-6 levels ER-positive disease TNF-alpha")
    );
    assert_eq!(values(&rows[0], "keyword"), ["marker"]);
    assert_eq!(rows[1].work.title, "Second");
    Ok(())
}

#[test]
fn compact_ris_exports_selected_by_the_record_header_remain_readable() -> Result<(), ParseError> {
    let rows = parse(Format::Ris, b"TY-JOUR\nTI-Title\nAB-Example\nER-")?;
    assert_eq!(rows[0].work.title, "Title");
    assert_eq!(rows[0].work.abstract_text.as_deref(), Some("Example"));
    Ok(())
}
