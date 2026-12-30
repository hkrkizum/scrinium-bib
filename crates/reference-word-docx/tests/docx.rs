use reference_domain::{Bibliography, CitationKey, Reference, ReferenceId, ReferenceKind};
use reference_word::{protocol::Work, xml::parse_source};
use reference_word_docx::{Document, Error, Rendered, Run};
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    path::Path,
};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

type Test = Result<(), Box<dyn std::error::Error>>;
type Parts = BTreeMap<String, String>;
const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const B: &str = "http://schemas.openxmlformats.org/officeDocument/2006/bibliography";
const TYPES: &str = "[Content_Types].xml";
const DOC: &str = "word/document.xml";
const SOURCES: &str = "customXml/item1.xml";
const PAGE: &str = r#"<w:fldSimple w:instr=" PAGE "><w:r><w:t>3</w:t></w:r></w:fldSimple>"#;
const GROUP: &str = r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> CITA</w:instrText></w:r><w:r><w:instrText>TION SCR1 \m SCR2 </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>[old]</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>"#;
const SINGLE: &str =
    r#"<w:fldSimple w:instr=" CITATION SCR1 "><w:r><w:t>One</w:t></w:r></w:fldSimple>"#;
const LIST: &str = r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText>BIBLIOGRAPHY</w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>A</w:t></w:r></w:p><w:p><w:r><w:t>B</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>"#;

fn source(id: i64) -> Result<String, &'static str> {
    let reference = Reference {
        id: ReferenceId(id),
        citation_key: CitationKey::new("private-key").ok_or("key")?,
        bibliography: Bibliography {
            kind: ReferenceKind::Book,
            title: format!("Study {id}"),
            authors: vec![],
            year: Some(2020),
            container_title: None,
            doi: None,
            pmid: None,
            abstract_text: Some("private note".into()),
            metadata: vec![],
        },
    };
    let work = Work::new(&"a".repeat(32), &reference)?;
    Ok(work
        .source_xml(&format!("SCR{id}"), None)
        .map_err(|_| "source")?
        .replace(&format!(" xmlns:b=\"{B}\""), ""))
}

fn rel(kind: &str, target: &str) -> String {
    format!(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}" Target="{target}"/></Relationships>"#
    )
}

fn fixture() -> Result<Parts, &'static str> {
    let xml = format!(
        r#"<w:document xmlns:w="{W}"><w:body><w:p><w:pPr><w:pStyle w:val="Body"/></w:pPr><w:r><w:t>Intro</w:t></w:r>{GROUP}{PAGE}{SINGLE}</w:p><w:p>{LIST}</w:p></w:body></w:document>"#
    );
    let data = format!(
        r#"<b:Sources xmlns:b="{B}">{}{}<b:Source><b:Tag>Manual</b:Tag><b:Title>Keep</b:Title></b:Source></b:Sources>"#,
        source(1)?,
        source(2)?
    );
    Ok(BTreeMap::from([
        (TYPES.into(),r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/customXml/itemProps1.xml" ContentType="application/vnd.openxmlformats-officedocument.customXmlProperties+xml"/></Types>"#.into()),
        ("_rels/.rels".into(),rel("officeDocument", DOC)),
        (DOC.into(), xml),
        ("word/_rels/document.xml.rels".into(),rel("customXml", "../customXml/item1.xml")),
        (SOURCES.into(),data),
        ("customXml/_rels/item1.xml.rels".into(),rel("customXmlProps", "itemProps1.xml")),
        ("customXml/itemProps1.xml".into(),format!(r#"<ds:datastoreItem xmlns:ds="http://schemas.openxmlformats.org/officeDocument/2006/customXml" ds:itemID="{{00000001-0000-0000-0000-000000000000}}"><ds:schemaRefs><ds:schemaRef ds:uri="{B}"/></ds:schemaRefs></ds:datastoreItem>"#)),
        ("word/styles.xml".into(), format!(r#"<w:styles xmlns:w="{W}"/>"#)),
    ]))
}

fn save(path: &Path, parts: &Parts) -> Test {
    let mut zip = ZipWriter::new(fs::File::create(path)?);
    for (name, data) in parts {
        zip.start_file(name, SimpleFileOptions::default())?;
        zip.write_all(data.as_bytes())?;
    }
    zip.finish()?;
    Ok(())
}

fn load(path: &Path) -> Result<Parts, Box<dyn std::error::Error>> {
    let mut zip = ZipArchive::new(fs::File::open(path)?)?;
    let mut parts = BTreeMap::new();
    for i in 0..zip.len() {
        let mut part = zip.by_index(i)?;
        let mut xml = String::new();
        part.read_to_string(&mut xml)?;
        roxmltree::Document::parse(&xml)?;
        parts.insert(part.name()?.into_owned(), xml);
    }
    Ok(parts)
}

fn replace(parts: &mut Parts, name: &str, old: &str, new: &str) {
    assert!(parts[name].contains(old));
    parts.insert(name.into(), parts[name].replacen(old, new, 1));
}

fn rendered() -> Rendered {
    let line = |s: &str| {
        vec![Run {
            text: s.into(),
            ..Default::default()
        }]
    };
    let mut group = line("1 & 2");
    group[0].superscript = true;
    let mut title = line("Study <One>");
    title[0].italic = true;
    Rendered {
        citations: vec![group, line("[1]")],
        bibliography: vec![title, line("Study two")],
    }
}

#[test]
fn inventories_multiple_occurrences_and_locks_only_owned_fields() -> Test {
    let dir = tempfile::tempdir()?;
    let input = dir.path().join("test.docx");
    let output = dir.path().join("csl.docx");
    let copy = dir.path().join("copy.docx");
    let fixture = fixture()?;
    save(&input, &fixture)?;
    let initial = fs::read(&input)?;
    let doc = Document::open(&input)?;
    doc.verify()?;
    let inventory = doc.inventory();
    assert_eq!(inventory.citations.len(), 2);
    assert_eq!(inventory.citations[0].tags, ["SCR1", "SCR2"]);
    assert_eq!(inventory.citations[1].tags, ["SCR1"]);
    assert_eq!(inventory.citations[0].text, "[old]");
    assert!(!inventory.citations[0].locked);
    assert!(inventory.sources.iter().all(|s| parse_source(s).is_ok()));
    assert_eq!(inventory.sources.len(), 3);
    let payload = r#"{"title":"A & B <test>"}"#;
    doc.csl_copy(&output, &rendered(), payload)?;
    assert_eq!(fs::read(&input)?, initial);
    assert!(doc.csl_copy(&input, &rendered(), payload).is_err());
    assert!(doc.submission_copy(&output).is_err());
    let parts = load(&output)?;
    assert_eq!(parts["word/styles.xml"], fixture["word/styles.xml"]);
    assert_eq!(parts[SOURCES], fixture[SOURCES]);
    assert!(parts[DOC].contains(PAGE));
    for text in [
        "Intro",
        "w:pStyle",
        "1 &amp; 2",
        "superscript",
        "Study &lt;One&gt;",
        "Study two",
    ] {
        assert!(parts[DOC].contains(text), "{text}");
    }
    let locked = Document::open(&output)?;
    locked.verify()?;
    let info = locked.inventory();
    assert_eq!(info.state.as_deref(), Some(payload));
    assert!(info.citations.iter().all(|f| f.locked));
    assert_eq!(info.citations[0].text, "1 & 2");
    assert!(info.bibliography.as_ref().is_some_and(|f| f.locked));
    assert!(locked.word_standard_copy(&copy).is_err());
    locked.csl_copy(&copy, &rendered(), "updated")?;
    let updated = Document::open(&copy)?;
    updated.verify()?;
    assert_eq!(updated.inventory().state.as_deref(), Some("updated"));
    assert_eq!(load(&copy)?.len(), parts.len());
    Ok(())
}

#[test]
fn rejects_edited_notation_and_preserves_version_one_snapshot_compatibility() -> Test {
    use reference_word_docx::draft::Syntax;

    const STATE: &str = "customXml/item2.xml";
    let dir = tempfile::tempdir()?;
    let input = dir.path().join("input.docx");
    let output = dir.path().join("formatted.docx");
    save(&input, &fixture()?)?;
    Document::open_with(&input, &Syntax::Pandoc)?.csl_copy(&output, &rendered(), "legacy")?;
    let mut parts = load(&output)?;
    replace(&mut parts, STATE, "pandoc", "standard");
    save(&input, &parts)?;
    assert!(matches!(Document::open(&input), Err(Error::Edited)));

    // Version 1 stored only the payload checksum and field fingerprints.
    let (_, rest) = parts[STATE].split_once("<payload>").ok_or("payload")?;
    let hash = "c49fea7425fa7f8699897a97c159c6690267d9003bb78c53fafa8fc15c325d84";
    let old = format!(
        r#"<state xmlns="urn:scrinium-bib:word:1" version="1" digest="{hash}"><payload>{rest}"#
    );
    parts.insert(STATE.into(), old);
    replace(&mut parts, DOC, "Intro", "Intro [@literal]");
    save(&input, &parts)?;
    let legacy = Document::open(&input)?;
    assert_eq!(legacy.inventory().state.as_deref(), Some("legacy"));
    legacy.verify_for_formatting()?;
    assert_eq!(
        Document::open_with(&input, &Syntax::Pandoc)?.verify_for_formatting(),
        Err(Error::Unsupported)
    );
    Ok(())
}

#[test]
fn static_and_standard_copies_are_independent_and_preserve_unrelated_data() -> Test {
    let dir = tempfile::tempdir()?;
    let input = dir.path().join("in.docx");
    let display = dir.path().join("view.docx");
    let final_copy = dir.path().join("submit.docx");
    let standard = dir.path().join("native.docx");
    save(&input, &fixture()?)?;
    let doc = Document::open(&input)?;
    doc.word_standard_copy(&standard)?;
    assert_eq!(load(&standard)?, fixture()?);
    let reopened = Document::open(&standard)?;
    reopened.verify()?;
    assert_eq!(reopened.inventory(), doc.inventory());
    assert_eq!(doc.word_standard_copy(&standard), Err(Error::Destination));
    assert_eq!(doc.word_standard_copy(&input), Err(Error::Destination));
    doc.csl_copy(&display, &rendered(), "snapshot")?;
    Document::open(&display)?.submission_copy(&final_copy)?;
    let parts = load(&final_copy)?;
    assert!(parts[DOC].contains("Study two") && parts[DOC].contains(PAGE));
    assert!(parts[SOURCES].contains("Manual") && !parts[SOURCES].contains("SCR1"));
    assert_eq!(parts.len(), fixture()?.len());
    for word in [
        "Scrinium:",
        "snapshot",
        "CITATION",
        "BIBLIOGRAPHY",
        "fldLock",
    ] {
        assert!(parts.values().all(|part| !part.contains(word)), "{word}");
    }
    Ok(())
}

#[test]
fn edited_results_and_unresolved_sources_block_all_writes() -> Test {
    let dir = tempfile::tempdir()?;
    let input = dir.path().join("in.docx");
    let output = dir.path().join("out.docx");
    let copy = dir.path().join("copy.docx");
    save(&input, &fixture()?)?;
    Document::open(&input)?.csl_copy(&output, &rendered(), "state")?;
    let mut parts = load(&output)?;
    replace(&mut parts, DOC, "1 &amp; 2", "edited");
    save(&input, &parts)?;
    let edited = Document::open(&input)?;
    assert_eq!(edited.verify(), Err(Error::Edited));
    assert!(edited.submission_copy(&copy).is_err());
    assert!(edited.csl_copy(&copy, &rendered(), "state").is_err());
    for tag in ["Manual", "Missing"] {
        let mut parts = fixture()?;
        replace(&mut parts, DOC, "SCR2", tag);
        save(&input, &parts)?;
        let mixed = Document::open(&input)?;
        assert_eq!(mixed.inventory().citations[0].tags[1], tag);
        assert!(mixed.verify().is_err());
        assert!(mixed.word_standard_copy(&copy).is_err());
        assert!(mixed.submission_copy(&copy).is_err());
        assert!(!copy.exists());
    }
    Ok(())
}

#[test]
fn locked_field_matching_uses_complete_codes_and_consumes_each_result_once() -> Test {
    let dir = tempfile::tempdir()?;
    let input = dir.path().join("in.docx");
    let display = dir.path().join("view.docx");
    save(&input, &fixture()?)?;
    Document::open(&input)?.csl_copy(&display, &rendered(), "state")?;
    let original = load(&display)?;
    let xml = roxmltree::Document::parse(&original[DOC])?;
    let simple = xml
        .descendants()
        .find(|n| {
            n.attribute((W, "instr"))
                .is_some_and(|s| s.contains("CITATION"))
        })
        .ok_or("missing")?;
    let single = &original[DOC][simple.range()];
    for (replacement, valid) in [
        (String::new(), true),
        (format!("{single}{SINGLE}"), true),
        (format!("{single}{single}"), false),
        (single.replace("CITATION SCR1", r"CITATION SCR1 \n"), false),
        (
            single.replace("CITATION SCR1", r"CITATION SCR1 \p 15"),
            false,
        ),
        (single.replace("fldLock=\"1\"", "fldLock=\"false\""), false),
    ] {
        let mut parts = original.clone();
        replace(&mut parts, DOC, single, &replacement);
        save(&input, &parts)?;
        assert_eq!(
            Document::open(&input)?.verify().is_ok(),
            valid,
            "{replacement}"
        );
    }
    let mut parts = original.clone();
    replace(&mut parts, DOC, single, "");
    replace(
        &mut parts,
        DOC,
        "<w:r><w:t>Intro",
        &format!("{single}<w:r><w:t>Intro"),
    );
    save(&input, &parts)?;
    let reordered = Document::open(&input)?;
    reordered.verify()?;
    assert_eq!(reordered.inventory().citations[0].tags, ["SCR1"]);
    replace(&mut parts, DOC, r"SCR1 \m SCR2", r"SCR1 \m SCR2 \y");
    save(&input, &parts)?;
    assert_eq!(Document::open(&input)?.verify(), Err(Error::Edited));
    Ok(())
}

#[test]
fn refuse_unsafe_ambiguous_and_external_field_contexts() -> Test {
    let dir = tempfile::tempdir()?;
    let input = dir.path().join("in.docx");
    for (old, new) in [
        ("CITATION SCR1", "ADDIN EN.CITE"),
        ("CITATION SCR1", "ADDIN ZOTERO_ITEM"),
        ("CITATION SCR1", "DDEAUTO"),
        ("BIBLIOGRAPHY", r"BIBLIOGRAPHY \m Manual"),
        ("<w:body>", "<w:body><w:ins/>"),
        ("<w:body>", "<w:body><w:documentProtection/>"),
        ("<w:body>", "<w:body><w:altChunk/>"),
        ("separate", "end"),
        ("<w:t>[old]</w:t>", "<w:drawing/>"),
        ("<w:t>[old]</w:t>", "<w:bookmarkStart/>"),
        ("<w:r><w:fldChar", "<w:r><w:t>other</w:t><w:fldChar"),
    ] {
        let mut parts = fixture()?;
        replace(&mut parts, DOC, old, new);
        save(&input, &parts)?;
        assert!(Document::open(&input).is_err(), "{new}");
    }
    for (path, data) in [
        (
            "word/header1.xml",
            format!(r#"<w:hdr xmlns:w="{W}"><w:p>{SINGLE}</w:p></w:hdr>"#),
        ),
        ("word/vbaProject.bin", "test".into()),
        ("word/../out.xml", "<test/>".into()),
        ("word/DOCUMENT.xml", "<test/>".into()),
        (
            "word/file.xml",
            r#"<!DOCTYPE test [<!ENTITY x "bad">]><test>&x;</test>"#.into(),
        ),
        ("word/large.xml", " ".repeat(16 * 1024 * 1024 + 1)),
    ] {
        let mut parts = fixture()?;
        parts.insert(path.into(), data);
        save(&input, &parts)?;
        assert!(Document::open(&input).is_err(), "{path}");
    }
    Ok(())
}

#[test]
fn reject_tampered_sources_outputs_and_stale_input_before_publishing() -> Test {
    let dir = tempfile::tempdir()?;
    let input = dir.path().join("source.docx");
    let output = dir.path().join("out.docx");
    let mut parts = fixture()?;
    save(&input, &parts)?;
    let doc = Document::open(&input)?;
    let mut bad = rendered();
    bad.citations.clear();
    assert!(doc.csl_copy(&output, &bad, "bad").is_err());
    assert!(doc.csl_copy(&output, &rendered(), "\0").is_err());
    assert!(doc.submission_copy(&dir.path().join("bad.docm")).is_err());
    replace(&mut parts, SOURCES, "Study 1", "Manual edit");
    save(&input, &parts)?;
    assert_eq!(doc.check_current(), Err(Error::Changed));
    assert_eq!(doc.word_standard_copy(&output), Err(Error::Changed));
    assert_eq!(Document::open(&input)?.verify(), Err(Error::Edited));
    assert!(!output.exists());
    Ok(())
}

#[test]
fn remove_only_word_native_content_controls_from_the_submission_copy() -> Test {
    let dir = tempfile::tempdir()?;
    let input = dir.path().join("in.docx");
    let display = dir.path().join("view.docx");
    let output = dir.path().join("out.docx");
    let mut parts = fixture()?;
    let wrap = |name: &str, content: &str| {
        format!(
            r#"<w:sdt><w:sdtPr><w:id w:val="10"/><w:{name}/></w:sdtPr><w:sdtContent>{content}</w:sdtContent></w:sdt>"#
        )
    };
    let other = wrap("text", "<w:r><w:t>Keep me</w:t></w:r>");
    replace(&mut parts, DOC, GROUP, &wrap("citation", GROUP));
    replace(&mut parts, DOC, PAGE, &format!("{PAGE}{other}"));
    let block = format!("<w:p>{LIST}</w:p>");
    replace(&mut parts, DOC, &block, &wrap("bibliography", &block));
    save(&input, &parts)?;
    Document::open(&input)?.csl_copy(&display, &rendered(), "state")?;
    let updated = load(&display)?;
    assert!(updated[DOC].contains("<w:citation/>"));
    Document::open(&display)?.submission_copy(&output)?;
    let submitted = load(&output)?;
    assert!(submitted[DOC].contains(&other));
    assert!(!submitted[DOC].contains("<w:citation/>"));
    assert!(!submitted[DOC].contains("<w:bibliography/>"));
    assert!(submitted[DOC].contains("Study two"));
    Ok(())
}

#[test]
fn absent_bibliography_becomes_one_editable_locked_field_before_section_properties() -> Test {
    let dir = tempfile::tempdir()?;
    let input = dir.path().join("in.docx");
    let output = dir.path().join("formatted.docx");
    let final_copy = dir.path().join("submit.docx");
    let mut parts = fixture()?;
    replace(
        &mut parts,
        DOC,
        &format!("<w:p>{LIST}</w:p>"),
        "<w:sectPr/>",
    );
    save(&input, &parts)?;
    let original = Document::open(&input)?;
    assert!(original.inventory().bibliography.is_none());
    original.csl_copy(&output, &rendered(), "first")?;
    let copy = Document::open(&output)?;
    copy.verify()?;
    let bibliography = copy
        .inventory()
        .bibliography
        .as_ref()
        .ok_or("missing new bibliography")?;
    assert!(bibliography.locked);
    assert_eq!(bibliography.text, "Study <One>\nStudy two");
    let parts = load(&output)?;
    assert!(parts[DOC].contains("</w:p><w:sectPr/>"));
    copy.csl_copy(&final_copy, &rendered(), "second")?;
    assert_eq!(load(&final_copy)?[DOC].matches("BIBLIOGRAPHY").count(), 1);
    Ok(())
}

#[test]
fn malformed_packages_and_ambiguously_linked_snapshots_are_never_rewritten() -> Test {
    let dir = tempfile::tempdir()?;
    let input = dir.path().join("in.docx");
    let output = dir.path().join("out.docx");
    let original = fixture()?;
    save(&input, &original)?;
    Document::open(&input)?.csl_copy(&output, &rendered(), "snapshot")?;
    let csl = load(&output)?;
    for part in [
        DOC,
        "customXml/itemProps2.xml",
        "customXml/_rels/item2.xml.rels",
    ] {
        let mut parts = csl.clone();
        parts.remove(part);
        save(&input, &parts)?;
        assert!(Document::open(&input).is_err(), "{part}");
    }
    for (path, old, new) in [
        (
            "word/_rels/document.xml.rels",
            "../customXml/item2.xml",
            "../customXml/item1.xml",
        ),
        ("customXml/item2.xml", "snapshot", "tampered"),
        (
            "customXml/_rels/item1.xml.rels",
            "itemProps1.xml",
            "itemProps2.xml",
        ),
        (
            "customXml/itemProps2.xml",
            "urn:scrinium-bib:word:1",
            "urn:other",
        ),
        (TYPES, "itemProps2.xml", "other.xml"),
    ] {
        let mut parts = csl.clone();
        replace(&mut parts, path, old, new);
        save(&input, &parts)?;
        assert!(Document::open(&input).is_err(), "{path}");
    }
    Ok(())
}

#[test]
fn publication_rechecks_bytes_even_if_an_atomic_save_preserves_length_and_time() -> Test {
    let dir = tempfile::tempdir()?;
    let input = dir.path().join("source.docx");
    let saved = dir.path().join("replacement.docx");
    let output = dir.path().join("out.docx");
    save(&input, &fixture()?)?;
    let doc = Document::open(&input)?;
    let meta = input.metadata()?;
    let mut bytes = fs::read(&input)?;
    let first = bytes.first_mut().ok_or("empty package")?;
    *first ^= 1;
    fs::write(&saved, bytes)?;
    fs::File::options()
        .write(true)
        .open(&saved)?
        .set_modified(meta.modified()?)?;
    fs::rename(&saved, &input)?;
    assert_eq!(input.metadata()?.modified()?, meta.modified()?);
    assert_eq!(input.metadata()?.len(), meta.len());
    assert_eq!(doc.check_publication(), Err(Error::Changed));
    assert_eq!(doc.word_standard_copy(&output), Err(Error::Changed));
    assert!(!output.exists());
    Ok(())
}
