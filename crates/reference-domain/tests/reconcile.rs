use reference_domain::{
    Author, Bibliography, MetadataField, ReferenceKind,
    reconcile::{self, Choice, Effect, Field, Selection},
};

fn works() -> (Bibliography, Bibliography) {
    let current = Bibliography {
        kind: ReferenceKind::Report,
        title: "Local title".into(),
        authors: vec![
            Author::Organization("Alpha".into()),
            Author::Organization("Beta".into()),
        ],
        year: None,
        container_title: None,
        doi: None,
        pmid: None,
        abstract_text: None,
        metadata: vec![MetadataField {
            name: "affiliation".into(),
            value: "Alpha institute".into(),
            author: Some(0),
        }],
    };
    let mut incoming = current.clone();
    incoming.title = "Revised title".into();
    incoming.authors.reverse();
    incoming.year = Some(2026);
    incoming.metadata[0].value = "Beta institute".into();
    (current, incoming)
}

#[test]
fn filling_gaps_and_adopting_author_order_keep_affiliations_on_the_right_author()
-> Result<(), &'static str> {
    let (current, incoming) = works();
    let blanks = reconcile::fill_blanks(&current, &incoming);
    assert_eq!(blanks, Selection::from([Field::Year, Field::Metadata(0)]));
    let filled = reconcile::fill_missing(&current, &incoming);
    assert_eq!(filled.title, current.title);
    assert_eq!(filled.year, incoming.year);
    assert_eq!(filled.authors, current.authors);
    assert_eq!(filled.metadata[0].author, Some(0));
    assert_eq!(filled.metadata[1].author, Some(1));
    assert_eq!(reconcile::apply(&current, &incoming, &blanks), Some(filled));

    let selection = Selection::from([Field::Authors, Field::Metadata(0)]);
    assert!(
        reconcile::choices(&current, &incoming, &selection).contains(&Choice {
            field: Field::Authors,
            effect: Effect::Replace,
        })
    );
    let reordered = reconcile::apply(&current, &incoming, &selection).ok_or("valid selection")?;
    assert_eq!(reordered.authors, incoming.authors);
    assert_eq!(reordered.year, None);
    assert_eq!(reordered.metadata[0].author, Some(1));
    assert_eq!(reordered.metadata[1].author, Some(0));
    Ok(())
}

#[test]
fn ambiguous_author_links_reject_the_whole_selection() {
    let (current, mut incoming) = works();
    incoming.authors.push(current.authors[0].clone());
    let selection = Selection::from([Field::Authors, Field::Year]);
    assert!(reconcile::apply(&current, &incoming, &selection).is_none());
}
