use super::super::model::format;
use super::{Example, example_error, label};
use reference_citation::{
    Result,
    catalog::Catalog,
    layout::{self, Layouts, Slot},
    output::Document,
};

const NLM: &str = "http://www.zotero.org/styles/nlm-citation-sequence";

fn slot(field: &str, prefix: &str, suffix: &str) -> Slot {
    Slot {
        field: field.into(),
        prefix: prefix.into(),
        suffix: suffix.into(),
    }
}

#[test]
fn blocked_and_empty_layout_feedback_explain_how_to_recover() {
    for (detail, message) in [
        (
            "Synthetic error (Style produced empty text)",
            "example-empty",
        ),
        (
            "Only disabled fields in layout for thesis",
            "example-disabled",
        ),
    ] {
        let reason = example_error(reference_citation::Error::Invalid(detail.into()));
        assert_ne!(label(message), "?");
        assert!(reason.contains(label(message)), "{reason}");
    }
}

#[test]
fn each_type_example_reaches_its_own_csl_branch_even_with_missing_fields() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let catalog = Catalog::open(dir.path())?;
    let base = catalog.draft(NLM, "Synthetic samples")?;
    let layouts: Layouts = layout::TYPES
        .iter()
        .map(|&kind| {
            (
                kind.to_owned(),
                vec![slot("title", &format!("[{kind}] "), "")],
            )
        })
        .collect();
    let xml = layout::apply(&base.xml, &layouts)?;
    for &kind in layout::TYPES {
        for sparse in [false, true] {
            let example = Example { kind, sparse }.reference()?;
            let output = format(&xml, "", &[example], &[])?;
            let plain = Document::new(&output.bibliography, false)?.plain;
            assert!(
                plain.contains(&format!("[{kind}] ")),
                "{kind} / {sparse} -> {plain}"
            );
        }
    }
    Ok(())
}

#[test]
fn thesis_example_shows_missing_university_affixes_and_empty_branch_feedback() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut catalog = Catalog::open(dir.path())?;
    let base = catalog.draft(NLM, "Synthetic thesis")?;
    let thesis = Example {
        kind: "thesis",
        sparse: false,
    };
    let full = thesis.reference()?;
    let sparse = Example {
        sparse: true,
        ..thesis
    }
    .reference()?;
    let render = |fields| layout::apply(&base.xml, &Layouts::from([("thesis".into(), fields)]));
    let xml = render(vec![slot("title", "", ""), slot("publisher", " [", "]")])?;
    let before = format(&base.xml, "", std::slice::from_ref(&full), &[])?;
    let with = format(&xml, "", std::slice::from_ref(&full), &[])?;
    let without = format(&xml, "", std::slice::from_ref(&sparse), &[])?;
    assert_ne!(before.bibliography, with.bibliography);
    assert!(
        Document::new(&with.bibliography, false)?
            .plain
            .contains("[Fictional University]")
    );
    let plain = Document::new(&without.bibliography, false)?.plain;
    assert!(
        !plain.contains(['[', ']']) && plain.contains(&sparse.bibliography.title),
        "{plain}"
    );
    catalog.apply(catalog.stage_edit(&xml)?, true)?;
    let saved = Catalog::open(dir.path())?.resolve(&base.info.id)?;
    assert_eq!(format(&saved.xml, "", &[full], &[])?, with);
    assert_eq!(
        format(&saved.xml, "", std::slice::from_ref(&sparse), &[])?,
        without
    );
    let empty = render(vec![slot("publisher", " [", "]")])?;
    assert_eq!(
        format(&empty, "", &[sparse], &[])
            .err()
            .map(example_error)
            .as_deref(),
        Some(label("example-empty"))
    );
    Ok(())
}
