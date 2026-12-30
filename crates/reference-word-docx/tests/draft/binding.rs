use super::*;
use reference_citation::catalog::Catalog;
use reference_domain::{Author, Bibliography, CitationKey, Reference, ReferenceId, ReferenceKind};
use reference_word::{field::Citation, protocol::Work};
use reference_word_docx::{Document, review::Review};
use std::{collections::HashMap, io::Read};
use zip::ZipArchive;

const LIB: &str = "1234567890abcdef1234567890abcdef";
pub(super) const NLM: &str = "http://www.zotero.org/styles/nlm-citation-sequence";
const B: &str = "http://schemas.openxmlformats.org/officeDocument/2006/bibliography";
const RELS: &str = "word/_rels/document.xml.rels";

fn work(id: i64, lib: &str) -> Result<Work, &'static str> {
    let reference = Reference {
        id: ReferenceId(id),
        citation_key: CitationKey::new("private-key").ok_or("key")?,
        bibliography: Bibliography {
            kind: ReferenceKind::JournalArticle,
            title: format!("Study {id}"),
            authors: vec![Author::Person {
                family: "Rowan".into(),
                given: "Avery".into(),
            }],
            year: Some(2020),
            container_title: Some("Journal & Notes".into()),
            doi: None,
            pmid: None,
            abstract_text: Some("private note".into()),
            metadata: vec![],
        },
    };
    Work::new(lib, &reference)
}

pub(super) fn library() -> Result<HashMap<String, Work>, &'static str> {
    Ok(HashMap::from([
        ("Alias-A".into(), work(7, LIB)?),
        ("B".into(), work(3, LIB)?),
        ("Unused".into(), work(8, LIB)?),
    ]))
}

pub(super) fn part(path: &Path, name: &str) -> Result<String, Box<dyn std::error::Error>> {
    let mut zip = ZipArchive::new(fs::File::open(path)?)?;
    let mut data = String::new();
    zip.by_name(name)?.read_to_string(&mut data)?;
    Ok(data)
}

#[test]
fn binds_group_page_occurrences_by_project_alias_and_skips_unused_records() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("paper.docx");
    let original = paragraph("[[cite:Alias-A; B]] [[cite:B, pp. 3-5]] [[cite:Alias-A]]");
    draft(&path, &original, &[])?;
    let before = fs::read(&path)?;
    let doc = Draft::open(&path)?.bind(&library()?)?;
    doc.verify()?;
    let info = doc.inventory();
    assert_eq!(info.sources.len(), 2);
    assert_eq!(info.citations.len(), 3);
    assert_eq!(info.citations[0].text, "[[cite:Alias-A; B]]");
    assert_eq!(info.citations[0].tags, ["SCR7", "SCR3"]);
    let second = Citation::parse(&info.citations[1].code).map_err(|_| "invalid code")?;
    assert_eq!(second.options.page, "3-5");
    assert_eq!(info.citations[2].tags, ["SCR7"]);
    assert_eq!(fs::read(&path)?, before);
    Ok(())
}

#[test]
fn refuses_unknown_or_mismatched_records_instead_of_partial_output() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("paper.docx");
    draft(&path, &paragraph("[[cite:Alias-A]] [[cite:B]]"), &[])?;
    let mut data = library()?;
    data.remove("B");
    assert!(matches!(
        Draft::open(&path)?.bind(&data),
        Err(Error::Unresolved)
    ));
    for record in [work(7, LIB)?, work(2, "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb")?] {
        data.insert("B".into(), record);
        assert!(matches!(
            Draft::open(&path)?.bind(&data),
            Err(Error::Unresolved)
        ));
    }
    Ok(())
}

#[test]
fn reuses_an_empty_bibliography_store_and_preserves_unrelated_custom_parts() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("paper.docx");
    let rels = format!(
        r#"<Relationships xmlns="{REL}"><Relationship Id="rId1" Type="{OFF}customXml" Target="../customXml/item2.xml"/><Relationship Id="rId2" Type="{OFF}customXml" Target="../customXml/item1.xml"/></Relationships>"#
    );
    let user = "<data xmlns=\"urn:test\">Unrelated</data>";
    let empty = format!(r#"<b:Sources xmlns:b="{B}" StyleName="Existing"/>"#);
    draft(
        &path,
        &paragraph("[[cite:B]]"),
        &[
            (RELS, &rels),
            ("customXml/item1.xml", user),
            ("customXml/item2.xml", &empty),
        ],
    )?;
    let doc = Draft::open(&path)?.bind(&library()?)?;
    let out = dir.path().join("preview.docx");
    let style = Catalog::open(dir.path())?.resolve(NLM)?;
    let layout = Review::read(doc.inventory())?.render(&style, "en-US")?;
    doc.csl_copy(&out, &layout.rendered, &layout.snapshot)?;
    assert_eq!(part(&out, "customXml/item1.xml")?, user);
    let bib = part(&out, "customXml/item2.xml")?;
    assert!(bib.contains("StyleName=\"Existing\"") && bib.contains("Scrinium:1:"));
    Document::open(&out)?.verify()?;
    Ok(())
}

#[test]
fn nlm_roundtrip_with_multiple_markers_per_run_and_split_xml_keeps_surrounding_prose() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("paper.docx");
    let body = r#"<w:p><w:r w:rsidR="00000000"><w:rPr><w:i/></w:rPr><w:t>&#x8ad6;&amp; [[cite:Al</w:t><w:t>ias</w:t></w:r><w:proofErr w:type="spellStart"/><w:r><w:rPr><w:b/></w:rPr><w:t>-A]] &#x524d; [[cite:B]][[cite:Alias-A]] &lt;tail&gt;</w:t></w:r></w:p>"#;
    draft(&path, body, &[])?;
    let doc = Draft::open(&path)?.bind(&library()?)?;
    let style = Catalog::open(dir.path())?.resolve(NLM)?;
    let review = Review::read(doc.inventory())?;
    let layout = review.render(&style, "en-US")?;
    assert_eq!(layout.rendered.citations[0], layout.rendered.citations[2]);
    assert_eq!(layout.rendered.bibliography.len(), 2);
    let out = dir.path().join("result.docx");
    doc.csl_copy(&out, &layout.rendered, &layout.snapshot)?;
    let reopened = Document::open(&out)?;
    reopened.verify()?;
    let check = Review::read(reopened.inventory())?.render(&style, "en-US")?;
    assert_eq!(layout.rendered, check.rendered);
    let document = part(&out, DOC)?;
    assert!(!document.contains("[[cite:"));
    let xml = roxmltree::Document::parse(&document)?;
    let prose = xml
        .descendants()
        .filter(|n| n.has_tag_name((W, "t")))
        .filter_map(|n| n.text())
        .collect::<String>();
    assert!(
        prose.starts_with("\u{8ad6}& (1) \u{524d} (2)(1) <tail>"),
        "{prose}"
    );
    assert_eq!(prose.matches("Study 7").count(), 1);
    assert_eq!(prose.matches("Study 3").count(), 1);
    assert!(!prose.contains("Study 8"));
    assert!(xml.descendants().any(|n| n.has_tag_name((W, "r"))
        && n.descendants().any(|c| c.has_tag_name((W, "b")))
        && n.descendants().any(|c| c.text() == Some(" <tail>"))));
    Ok(())
}

#[test]
fn approved_aliases_bind_once_preserving_sites_and_rejecting_conflicts() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("paper.docx");
    let text = "[[cite:Old; Alias-A; B]] [[cite:Old, p. 2]] [[cite:Alias-A, p. 8]]";
    draft(&path, &paragraph(text), &[])?;
    let before = fs::read(&path)?;
    let data = library()?;
    let aliases = HashMap::from([("Old".into(), "Alias-A".into())]);
    assert!(Draft::open(&path)?.bind(&data).is_err());
    let doc = Draft::open(&path)?.bind_with_aliases(&data, &aliases)?;
    let fields = &doc.inventory().citations;
    assert_eq!(fields.len(), 3);
    assert_eq!(fields[0].tags, ["SCR7", "SCR3"]);
    assert_eq!(fields[0].text, "[[cite:Old; Alias-A; B]]");
    let review = Review::read(doc.inventory())?;
    let style = Catalog::open(dir.path())?.resolve("http://www.zotero.org/styles/apa")?;
    let output = review.render(&style, "en-US")?;
    assert_eq!(output.rendered.bibliography.len(), 2);
    for (index, page) in [(1, "2"), (2, "8")] {
        let citation = &output.rendered.citations[index];
        let displayed = citation.iter().map(|r| r.text.as_str()).collect::<String>();
        assert!(displayed.contains(&format!("p. {page}")), "{displayed}");
    }
    assert_eq!(fs::read(&path)?, before);
    let mut conflict = data.clone();
    conflict.insert("Old".into(), work(23, LIB)?);
    assert!(matches!(
        Draft::open(&path)?.bind_with_aliases(&conflict, &aliases),
        Err(Error::Unresolved)
    ));
    let chain = HashMap::from([
        ("Old".into(), "Alias-A".into()),
        ("Alias-A".into(), "B".into()),
    ]);
    assert!(matches!(
        Draft::open(&path)?.bind_with_aliases(&data, &chain),
        Err(Error::Unresolved)
    ));
    Ok(())
}
