mod common;
use common::values;
use reference_domain::{Author, ReferenceKind};
use reference_import::{Format, ParseError, parse};

#[test]
fn xml_preserves_source_identity_and_distinguishes_label_and_accession_number()
-> Result<(), ParseError> {
    let record = r#"<record><database name="Demo.enl" path="private">Demo</database><rec-number>001</rec-number>
<foreign-keys><key app="EN" db-id="test-library">001</key></foreign-keys>
<ref-type name="Journal Article">17</ref-type>
<contributors><authors><author><style>Torres, Cam</style></author><author>Test Group,</author></authors></contributors>
<titles><title>A <style face="bold">B &amp; C</style> D</title><secondary-title>Journal</secondary-title></titles>
<dates><year>2019</year></dates><isbn>0123-4567</isbn><number>4</number>
<edition>2018-11-23</edition><custom2>PMC999</custom2><custom7>Private</custom7>
<keywords><keyword>K1</keyword><keyword>K2</keyword></keywords>
<label>label 1</label><accession-num>123</accession-num>
<notes><![CDATA[<private>]]></notes><research-notes>Other</research-notes>
<urls><pdf-urls><url>internal-pdf://123/file.pdf</url><url>../test.pdf</url></pdf-urls>
<related-urls><url>https://example.org</url></related-urls></urls></record>"#;
    let xml =
        format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><xml><records>{record}</records></xml>");
    let rows = parse(Format::EndNoteXml, xml.as_bytes())?;
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row.raw, record);
    assert_eq!(row.source_id.as_deref(), Some("test-library:001"));
    assert_eq!(row.key, None);
    assert_eq!(row.work.kind, ReferenceKind::JournalArticle);
    assert_eq!(row.work.title, "A B & C D");
    assert_eq!(row.work.year, Some(2019));
    assert_eq!(row.work.pmid.as_deref(), Some("123"));
    assert_eq!(
        row.work.authors[1],
        Author::Organization("Test Group".into())
    );
    assert_eq!(
        row.attachments,
        ["internal-pdf://123/file.pdf", "../test.pdf"]
    );
    for (field, value) in [
        ("issn", "0123-4567"),
        ("issue", "4"),
        ("notes", "<private>"),
        ("research-notes", "Other"),
        ("epub-date", "2018-11-23"),
        ("label", "label 1"),
        ("pmcid", "PMC999"),
        ("accession-number", "123"),
        ("custom7", "Private"),
        ("url", "https://example.org"),
    ] {
        assert_eq!(values(row, field), [value], "{field}");
    }
    assert_eq!(values(row, "keyword"), ["K1", "K2"]);
    assert!(!row.warnings.is_empty());
    Ok(())
}

#[test]
fn numeric_accessions_supply_pmids_without_changing_source_or_original_fields()
-> Result<(), ParseError> {
    let rows = parse(
        Format::EndNoteXml,
        br#"<records>
        <record><ref-type>17</ref-type><title>One</title><rec-number>72</rec-number>
        <accession-num>  <style>00123</style> </accession-num>
        <accession-num>pmid: 00123</accession-num></record>
        <record><ref-type>17</ref-type><title>Two</title>
        <accession-num> PMID: 00042 </accession-num></record>
        <record><ref-type>17</ref-type><title>Three</title>
        <accession-num>WOS:123</accession-num><accession-num>PMC123</accession-num>
        <accession-num>PMID:</accession-num><accession-num>12-34</accession-num></record>
        </records>"#,
    )?;
    assert_eq!(rows[0].work.pmid.as_deref(), Some("00123"));
    assert_eq!(rows[0].source_id.as_deref(), Some("72"));
    assert_eq!(
        values(&rows[0], "accession-number"),
        ["00123", "pmid: 00123"]
    );
    assert_eq!(rows[1].work.pmid.as_deref(), Some("00042"));
    assert_eq!(values(&rows[1], "accession-number"), ["PMID: 00042"]);
    assert_eq!(rows[2].work.pmid, None);
    assert_eq!(
        values(&rows[2], "accession-number"),
        ["WOS:123", "PMC123", "PMID:", "12-34"]
    );
    assert!(rows.iter().all(|row| row.warnings.is_empty()));
    Ok(())
}

#[test]
fn conflicting_accessions_keep_explicit_pmid_in_either_order() -> Result<(), ParseError> {
    for fields in [
        "<accession-num>PMID: 002</accession-num><pmid>001</pmid>",
        "<pmid>001</pmid><accession-num>PMID: 002</accession-num>",
        "<pmid>PMID: 001</pmid><accession-num>PMID: 002</accession-num>",
        "<accession-num>001</accession-num><accession-num>PMID: 002</accession-num>",
    ] {
        let xml = format!("<record><ref-type>17</ref-type><title>Test</title>{fields}</record>");
        let rows = parse(Format::EndNoteXml, xml.as_bytes())?;
        assert_eq!(rows[0].work.pmid.as_deref(), Some("001"));
        assert_eq!(values(&rows[0], "pmid"), ["002"]);
        assert!(values(&rows[0], "accession-number").contains(&"PMID: 002"));
        assert_eq!(rows[0].warnings, ["Conflicting PMIDs"]);
    }
    Ok(())
}

#[test]
fn type_changes_meaning_of_custom_fields_edition_and_editors() -> Result<(), ParseError> {
    let data=br#"<records>
    <record><ref-type name="Electronic Article">43</ref-type><custom3>PMC100</custom3></record>
    <record><ref-type name="Book Section">5</ref-type><edition>Third</edition><contributors><secondary-authors><author>Lee, Kim</author></secondary-authors></contributors></record>
    <record><ref-type name="New kind">17</ref-type><title>Review</title><custom2>xyz</custom2></record>
    </records>"#;
    let rows = parse(Format::EndNoteXml, data)?;
    assert_eq!(rows[0].work.kind, ReferenceKind::ElectronicArticle);
    assert_eq!(values(&rows[0], "pmcid"), ["PMC100"]);
    assert_eq!(rows[1].work.kind, ReferenceKind::Chapter);
    assert_eq!(values(&rows[1], "edition"), ["Third"]);
    assert_eq!(values(&rows[1], "editor"), ["Lee, Kim"]);
    assert_eq!(rows[2].work.kind, ReferenceKind::Other);
    assert_eq!(values(&rows[2], "source-type"), ["New kind"]);
    assert!(values(&rows[2], "pmcid").is_empty());
    assert!(!rows[2].warnings.is_empty());
    Ok(())
}

#[test]
fn refuse_entities_malformed_xml_and_misleading_encodings() {
    for xml in [
        r#"<!DOCTYPE records [<!ENTITY leak SYSTEM "file:///private">]><records><record><title>&leak;</title></record></records>"#,
        r#"<!DOCTYPE records [<!ENTITY x "data">]><records><record><title>&x;</title></record></records>"#,
        "<records><record></records>",
        "<other><record/></other>",
    ] {
        assert_eq!(
            parse(Format::EndNoteXml, xml.as_bytes()),
            Err(ParseError::Malformed)
        );
    }
    assert_eq!(
        parse(
            Format::EndNoteXml,
            br#"<?xml version="1.0" encoding="Shift_JIS"?><records/>"#
        ),
        Err(ParseError::InvalidEncoding)
    );
}

#[test]
fn repeated_identifiers_compare_as_they_do_in_library_search() -> Result<(), ParseError> {
    let xml = "<record><ref-type>17</ref-type><title>Paper</title>
    <pmid>\u{ff11}23</pmid><accession-num>123</accession-num>
    <doi>DOI:10.1000/Study</doi><doi>https://doi.org/10.1000/study</doi></record>";
    let rows = parse(Format::EndNoteXml, xml.as_bytes())?;
    assert!(rows[0].warnings.is_empty(), "{:?}", rows[0].warnings);
    assert_eq!(rows[0].work.pmid.as_deref(), Some("\u{ff11}23"));
    assert_eq!(rows[0].work.doi.as_deref(), Some("DOI:10.1000/Study"));
    assert_eq!(rows[0].raw, xml);
    Ok(())
}

#[test]
fn width_and_labels_are_consistent_for_accessions_and_explicit_pmids() -> Result<(), ParseError> {
    for tag in ["pmid", "accession-num"] {
        let xml = format!(
            "<record><title>Study</title><{tag}>PMID: \u{ff10}\u{ff11}23</{tag}><doi>https://doi.org.:443/10.1234/a?source=journal</doi></record>"
        );
        let rows = parse(Format::EndNoteXml, xml.as_bytes())?;
        assert_eq!(rows[0].work.pmid.as_deref(), Some("\u{ff10}\u{ff11}23"));
        assert_eq!(
            rows[0].work.doi.as_deref(),
            Some("https://doi.org.:443/10.1234/a?source=journal")
        );
        assert_eq!(rows[0].raw, xml);
    }
    for fields in [
        "<pmid>123</pmid><accession-num>\u{ff14}56</accession-num>",
        "<accession-num>\u{ff14}56</accession-num><pmid>123</pmid>",
    ] {
        let rows = parse(
            Format::EndNoteXml,
            format!("<record><title>Study</title>{fields}</record>").as_bytes(),
        )?;
        assert_eq!(rows[0].work.pmid.as_deref(), Some("123"));
        assert!(rows[0].warnings.iter().any(|w| w == "Conflicting PMIDs"));
    }
    Ok(())
}

#[test]
fn multiple_record_containers_must_not_silently_discard_references() {
    let xml = b"<xml><records><record><title>First</title></record></records><records><record><title>Second</title></record></records></xml>";
    assert_eq!(parse(Format::EndNoteXml, xml), Err(ParseError::Malformed));
}
