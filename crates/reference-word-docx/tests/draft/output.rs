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
    draft(
        &input,
        &paragraph("[[cite:Alias-A]] [[cite:B]] [[cite:Alias-A]]"),
        &[],
    )?;
    let saved = fs::read(&input)?;
    let (doc, layout) = prepared(&input, &library()?)?;
    doc.word_rendered_copy(&word, &layout.rendered)?;
    doc.submission_rendered_copy(&submission, &layout.rendered)?;
    let snapshot = dir.path().join("preview.docx");
    fs::write(&snapshot, doc.submission_bytes(&layout.rendered)?)?;
    assert_eq!(part(&snapshot, DOC)?, part(&submission, DOC)?);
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
        assert!(!xml.contains("[[cite:"));
        assert!(xml.find("Study 3") < xml.find("<w:sectPr"));
    }
    let plain = part(&submission, DOC)?;
    assert!(
        !plain.contains("CITATION")
            && !plain.contains("BIBLIOGRAPHY")
            && !plain.contains("fldChar")
    );
    // A static export should never add an XML data store or relationships.
    let archive = zip::ZipArchive::new(fs::File::open(&submission)?)?;
    let original = zip::ZipArchive::new(fs::File::open(&input)?)?;
    assert_eq!(archive.len(), original.len());
    for name in original.file_names() {
        let name = name?;
        if name == DOC {
            continue;
        }
        assert_eq!(part(&input, &name)?, part(&submission, &name)?);
    }
    Ok(())
}

#[test]
fn draft_exports_never_clobber_or_publish_stale_results() -> Test {
    let dir = tempfile::tempdir()?;
    let input = dir.path().join("draft.docx");
    let output = dir.path().join("existing.docx");
    draft(&input, &paragraph("[[cite:B]]"), &[])?;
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

#[test]
fn rechecks_project_after_staging_before_every_publication() -> Test {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("author.docx");
    let dest = dir.path().join("target.docx");
    draft(&source, &paragraph("[[cite:Alias-A]]"), &[])?;
    let (document, layout) = prepared(&source, &library()?)?;
    let live = Arc::new(AtomicBool::new(true));
    let check = live.clone();
    let guarded = document.with_publish_guard(move || check.load(Ordering::SeqCst));
    live.store(false, Ordering::SeqCst);
    assert_eq!(guarded.check_publication(), Err(Error::Changed));
    assert_eq!(
        guarded.submission_bytes(&layout.rendered),
        Err(Error::Changed)
    );
    assert_eq!(
        guarded.word_rendered_copy(&dest, &layout.rendered),
        Err(Error::Changed)
    );
    assert_eq!(
        guarded.csl_copy(&dest, &layout.rendered, &layout.snapshot),
        Err(Error::Changed)
    );
    assert_eq!(
        guarded.submission_rendered_copy(&dest, &layout.rendered),
        Err(Error::Changed)
    );
    assert!(!dest.exists());
    live.store(true, Ordering::SeqCst);
    guarded.word_rendered_copy(&dest, &layout.rendered)?;
    Ok(())
}

#[test]
fn managed_copy_with_new_unresolved_marker_cannot_be_submitted() -> Test {
    let dir = tempfile::tempdir()?;
    let original = dir.path().join("mixed.docx");
    let sample = dir.path().join("draft.docx");
    let standard = dir.path().join("standard.docx");
    draft(
        &sample,
        &paragraph("[[cite:Alias-A]] [@somthing-comment]"),
        &[],
    )?;
    let (doc, layout) = prepared(&sample, &library()?)?;
    doc.word_rendered_copy(&standard, &layout.rendered)?;
    Document::open(&standard)?.verify_for_formatting()?;
    assert_eq!(
        Document::open_with(&standard, &Syntax::Pandoc)?.verify_for_formatting(),
        Err(Error::Unsupported)
    );
    let mut source = zip::ZipArchive::new(fs::File::open(standard)?)?;
    let mut writer = ZipWriter::new(fs::File::create(&original)?);
    for i in 0..source.len() {
        use std::io::Read;
        let mut part = source.by_index(i)?;
        let name = part.name()?.into_owned();
        writer.start_file(&name, SimpleFileOptions::default())?;
        if name == DOC {
            let mut text = String::new();
            part.read_to_string(&mut text)?;
            writer.write_all(
                text.replace(
                    "<w:body>",
                    "<w:body><w:p><w:r><w:t>[</w:t></w:r><w:r><w:t>[cite:B]]</w:t></w:r></w:p>",
                )
                .as_bytes(),
            )?;
        } else {
            std::io::copy(&mut part, &mut writer)?;
        }
    }
    writer.finish()?;
    let loaded = Document::open(&original)?;
    assert_eq!(loaded.verify_for_formatting(), Err(Error::Unsupported));
    Ok(())
}
