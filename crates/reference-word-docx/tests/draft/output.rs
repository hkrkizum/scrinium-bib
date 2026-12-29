use super::binding::{NLM, library, part};
use super::*;
use reference_citation::catalog::Catalog;
use reference_word::protocol::Work;
use reference_word_docx::{Document, review::Review};
use std::collections::HashMap;

fn prepared(
    path: &Path,
    works: &HashMap<String, Work>,
) -> Result<(Document, reference_word_docx::review::Layout), Box<dyn std::error::Error>> {
    let doc = Draft::open(path)?.bind(works)?;
    let style = Catalog::open(path.parent().ok_or("parent")?)?.resolve(NLM)?;
    let layout = Review::read(doc.inventory())?.render(&style, "en-US")?;
    Ok((doc, layout))
}

#[test]
fn word_native_and_static_copies_have_visible_results_and_exactly_one_bibliography() -> Test {
    let dir = tempfile::tempdir()?;
    let input = dir.path().join("draft.docx");
    let word = dir.path().join("native.docx");
    let submission = dir.path().join("submit.docx");
    draft(&input, &paragraph("[@Alias-A] [@B] [@Alias-A]"), &[])?;
    let saved = fs::read(&input)?;
    let (doc, layout) = prepared(&input, &library()?)?;
    doc.word_rendered_copy(&word, &layout.rendered)?;
    doc.submission_rendered_copy(&submission, &layout.rendered)?;
    assert_eq!(saved, fs::read(&input)?);
    let reread = Document::open(&word)?;
    reread.verify()?;
    let inventory = reread.inventory();
    assert!(inventory.state.is_none());
    assert_eq!(inventory.sources.len(), 2);
    assert!(inventory.citations.iter().all(|f| !f.locked));
    assert_eq!(
        inventory
            .citations
            .iter()
            .map(|f| f.text.as_str())
            .collect::<Vec<_>>(),
        ["(1)", "(2)", "(1)"]
    );
    let bib = inventory
        .bibliography
        .as_ref()
        .ok_or("missing bibliography")?;
    assert!(!bib.locked);
    assert_eq!(bib.text.lines().count(), 2);
    let again = dir.path().join("second.docx");
    reread.word_rendered_copy(&again, &layout.rendered)?;
    assert_eq!(Document::open(&again)?.inventory(), inventory);
    let static_doc = Document::open(&submission)?;
    assert_eq!(static_doc.inventory(), &Default::default());
    for path in [&word, &submission] {
        let xml = part(path, DOC)?;
        assert_eq!(xml.matches("Study 7").count(), 1);
        assert_eq!(xml.matches("Study 3").count(), 1);
        assert!(!xml.contains("[@"));
        assert!(xml.find("Study 3") < xml.find("<w:sectPr"));
    }
    let plain = part(&submission, DOC)?;
    assert!(
        !plain.contains("CITATION")
            && !plain.contains("BIBLIOGRAPHY")
            && !plain.contains("fldChar")
    );
    assert!(!part(&submission, "customXml/item1.xml")?.contains("Scrinium:1"));
    Ok(())
}

#[test]
fn draft_exports_never_clobber_or_publish_stale_results() -> Test {
    let dir = tempfile::tempdir()?;
    let input = dir.path().join("draft.docx");
    let output = dir.path().join("existing.docx");
    draft(&input, &paragraph("[@B]"), &[])?;
    let (doc, layout) = prepared(&input, &library()?)?;
    fs::write(&output, b"keep me")?;
    assert_eq!(
        doc.word_rendered_copy(&output, &layout.rendered),
        Err(Error::Destination)
    );
    assert_eq!(
        doc.submission_rendered_copy(&input, &layout.rendered),
        Err(Error::Destination)
    );
    assert_eq!(fs::read(&output)?, b"keep me");
    draft(&input, &paragraph("changed"), &[])?;
    let stale = dir.path().join("stale.docx");
    assert_eq!(
        doc.word_rendered_copy(&stale, &layout.rendered),
        Err(Error::Changed)
    );
    assert_eq!(
        doc.submission_rendered_copy(&stale, &layout.rendered),
        Err(Error::Changed)
    );
    assert!(!stale.exists());
    Ok(())
}
