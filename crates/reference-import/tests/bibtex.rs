mod common;
use common::values;
use reference_domain::{Author, ReferenceKind};
use reference_import::{Format, ParseError, parse};

#[test]
fn scholar_bibtex_keeps_raw_case_and_parses_persons_and_groups() -> Result<(), ParseError> {
    let article = r#"@article{StudyA,
        title = {Testing {DNA} in {S\~ao} Paulo \& {Z{\"u}rich}},
        author = {Garc{\'i}a, Ana and {Research and Care Group} and P. Lee},
        journal = "Journal (Part 2)", volume=42, number={4}, pages={943--963},
        year=1987, publisher={P}, month=jan,
        Keywords = {one, two}, Custom = {retain}, Custom = "again",
    }"#;
    let data = format!(
        "% comment @fake\n{article}\n@inproceedings(Next, title=\"Second\", booktitle={{Conf}} # \" 2024\", organization={{Group}})"
    );
    let rows = parse(Format::BibTex, data.as_bytes())?;
    assert_eq!(rows.len(), 2);
    let row = &rows[0];
    assert_eq!(row.raw, article);
    assert_eq!(row.key.as_deref(), Some("StudyA"));
    assert_eq!(row.source_id, row.key);
    assert_eq!(
        row.work.title,
        "Testing DNA in S\u{e3}o Paulo & Z\u{fc}rich"
    );
    assert_eq!(row.work.year, Some(1987));
    assert_eq!(
        row.work.authors,
        [
            Author::Person {
                family: "Garc\u{ed}a".into(),
                given: "Ana".into()
            },
            Author::Organization("Research and Care Group".into()),
            Author::Person {
                family: "Lee".into(),
                given: "P.".into()
            }
        ]
    );
    assert_eq!(row.work.doi, None);
    assert_eq!(row.work.abstract_text, None);
    assert_eq!(values(row, "month"), ["jan"]);
    assert_eq!(values(row, "issue"), ["4"]);
    assert_eq!(values(row, "keyword"), ["one", "two"]);
    assert_eq!(values(row, "Custom"), ["retain", "again"]);
    assert_eq!(rows[1].work.kind, ReferenceKind::ConferencePaper);
    assert_eq!(rows[1].work.container_title.as_deref(), Some("Conf 2024"));
    assert_eq!(values(&rows[1], "organization"), ["Group"]);
    Ok(())
}

#[test]
fn declarations_and_file_fields_remain_inert() -> Result<(), ParseError> {
    let bib=br#"@comment{unused @misc{x}}
@string{example = "Journal"}
@preamble{"\input{private}"}
@article{trial, title="One, {two}", journal=example, file={one.pdf;../two.pdf}, doi={10.1/y}, pmid={0007}, abstract={A}}
@unknown{key, title={A \unknown{title}}}"#;
    let rows = parse(Format::BibTex, bib)?;
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].work.container_title.as_deref(), Some("Journal"));
    assert_eq!(rows[0].attachments, ["one.pdf", "../two.pdf"]);
    assert_eq!(rows[0].work.doi.as_deref(), Some("10.1/y"));
    assert_eq!(rows[0].work.pmid.as_deref(), Some("0007"));
    assert_eq!(rows[1].work.kind, ReferenceKind::Other);
    assert!(!rows[1].warnings.is_empty());
    Ok(())
}

#[test]
fn reject_truncation_and_unbalanced_braces_without_recursion() {
    for input in [
        "@article{foo, title={bar}",
        "@book{a, author=\"John}",
        "@article{x, title={{bad}}",
        "@article{x,title = }",
        "@article{x, title=123 junk}",
        "@@@",
    ] {
        assert_eq!(
            parse(Format::BibTex, input.as_bytes()),
            Err(ParseError::Malformed),
            "{input}"
        );
    }
    let nested = format!("@book{{x,title={}", "{".repeat(50000));
    assert_eq!(
        parse(Format::BibTex, nested.as_bytes()),
        Err(ParseError::Malformed)
    );
}

#[test]
fn individually_braced_name_parts_are_not_organizations() -> Result<(), ParseError> {
    let row = parse(Format::BibTex, br#"@article{x,title={Trial},author={{Smith}, {Jane} and {Research and {Care}, Group} and {Joe} {Jones}}}"#)?.remove(0);
    assert_eq!(
        row.work.authors,
        [
            Author::Person {
                family: "Smith".into(),
                given: "Jane".into()
            },
            Author::Organization("Research and Care, Group".into()),
            Author::Person {
                family: "Jones".into(),
                given: "Joe".into()
            },
        ]
    );
    Ok(())
}

#[test]
fn getting_started_download_imports_the_practice_article() -> Result<(), ParseError> {
    let bib = include_bytes!("../../../examples/getting-started/forest.bib");
    let rows = parse(Format::BibTex, bib)?;
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row.key.as_deref(), Some("Aoki2024"));
    assert_eq!(row.work.title, "\u{68ee}\u{6797}\u{306e}\u{89b3}\u{5bdf}");
    assert_eq!(row.work.year, Some(2024));
    assert_eq!(
        row.work.container_title.as_deref(),
        Some("\u{751f}\u{614b}\u{3068}\u{74b0}\u{5883}")
    );
    assert_eq!(
        row.work.authors,
        [Author::Person {
            family: "\u{9752}\u{6728}".into(),
            given: "\u{9065}".into()
        }]
    );
    Ok(())
}
