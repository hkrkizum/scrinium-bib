use super::{Catalog, rank};
use crate::ui::styles::model;
type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn installed_copies_participate_and_rank_uses_the_selected_work_and_locale() -> TestResult {
    let root = tempfile::tempdir()?;
    let mut catalog = Catalog::open(root.path())?;
    let apa = "http://www.zotero.org/styles/apa";
    let copy = catalog.duplicate(apa, "Example house style")?;
    let mut works = model::samples(Some(1))?;
    works[0].bibliography.title = "Field notes on imaginary archives".into();
    let output = model::format(&catalog.resolve(apa)?.xml, "en-GB", &works, &[])?;
    let example = output.bibliography[0]
        .iter()
        .map(|r| r.text.as_str())
        .collect::<String>();
    let rows = rank(&catalog, "en-GB", &works[0], &example, 0, 64);
    assert_eq!(rows.len(), catalog.styles().len());
    assert_eq!(rows[0].id, apa);
    assert_eq!(rows[0].percent, 100);
    assert!(rows[0].preview.contains("imaginary archives"));
    assert!(
        rows.iter()
            .any(|row| row.id == copy.id && row.percent == 100)
    );
    assert!(
        rows.windows(2)
            .all(|pair| pair[0].percent >= pair[1].percent)
    );
    Ok(())
}

#[test]
fn raised_numbers_and_square_brackets_rank_above_different_enclosures() -> TestResult {
    let root = tempfile::tempdir()?;
    let catalog = Catalog::open(root.path())?;
    let works = model::samples(Some(0))?;
    let raised = rank(&catalog, "", &works[0], "\u{b9}", 0, 64);
    assert!(!raised.is_empty());
    assert!(raised[0].id.ends_with("/american-medical-association"));
    assert_eq!(raised[0].percent, 100);
    let brackets = rank(&catalog, "", &works[0], "[32]", 0, 64);
    assert!(brackets[0].id.ends_with("/elsevier-with-titles"));
    assert!(brackets[0].percent > brackets[1].percent);
    Ok(())
}

#[test]
fn bounded_runs_skip_unrenderable_styles_and_resume_at_the_next_style() -> TestResult {
    let root = tempfile::tempdir()?;
    let catalog = Catalog::open(root.path())?;
    let works = model::samples(Some(0))?;
    let rows = rank(&catalog, "", &works[0], "(4)", 2, 2);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].id, catalog.styles()[2].id);
    let invalid = rank(&catalog, "!", &works[0], "(4)", 0, 2);
    assert!(invalid.is_empty());
    Ok(())
}
