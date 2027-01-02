//! Crossing a display, storage or publication boundary must not change identity.
use proptest::{collection::vec, prelude::*, test_runner::TestCaseError};
use reference_domain::{
    Bibliography, CitationKey, Reference, ReferenceId, ReferenceKind, citation_id,
    pdf_text::{Flow, Segment},
    public_link::has_credentials,
    relations::{Relation, network},
    valid_citation_label, valid_quarto_key,
    worksheet::{Cell, FieldKind, FieldSpec},
};
use std::collections::BTreeSet;

#[test]
fn every_reference_kind_has_an_unambiguous_storage_code() {
    let mut codes = BTreeSet::new();
    for &kind in ReferenceKind::ALL {
        assert!(!kind.as_str().is_empty());
        assert!(codes.insert(kind.as_str()));
        assert_eq!(ReferenceKind::from_code(kind.as_str()), Some(kind));
    }
}

fn paper(id: i64) -> Result<Reference, TestCaseError> {
    Ok(Reference {
        id: ReferenceId(id),
        citation_key: CitationKey::new(format!("k{id}"))
            .ok_or_else(|| TestCaseError::fail("invalid fixture key"))?,
        bibliography: Bibliography {
            kind: ReferenceKind::Report,
            title: format!("Report {id}"),
            authors: vec![],
            container_title: None,
            year: None,
            doi: None,
            pmid: None,
            abstract_text: None,
            metadata: vec![],
        },
    })
}

proptest! {
    #[test]
    fn changing_a_display_hint_never_renames_the_publication(
        token in any::<[u8; 16]>(),
        label in r"[a-zA-Z0-9_\x{4e00}-\x{9fa0}]{0,80}",
    ) {
        let id = citation_id(token);
        let key = paper(1)?.citation_key.with_token(token).with_label(Some(label.clone()));
        prop_assert!(valid_citation_label(&label));
        let invalid = format!("{label}\n");
        prop_assert!(!valid_citation_label(&invalid));
        prop_assert_eq!(key.label(), label);
        prop_assert_eq!(key.as_str(), "k1");
        prop_assert_eq!(key.publication(), id);
        prop_assert!(valid_quarto_key(key.publication()));
    }

    #[test]
    fn nonzero_measurements_do_not_become_zero_and_infinities_are_rejected(
        value in any::<f64>(), mantissa in 1..1000_i32, exponent in 400..999,
    ) {
        let number = FieldSpec::new("Measure", FieldKind::Number);
        let accepts = |s| number.accepts(&Cell::Value(s));
        prop_assert_eq!(accepts(value.to_string()), value.is_finite());
        let too_small = format!("{mantissa}e-{exponent}");
        let too_large = format!("{mantissa}e{exponent}");
        prop_assert!(!accepts(too_small));
        prop_assert!(!accepts(too_large));
        let zero = format!("0e-{exponent}");
        prop_assert!(accepts(zero));
    }

    #[test]
    fn project_edges_are_scoped_and_keep_direction(
        count in 0_i64..8, links in vec((0_i64..10, 0_i64..10), 0..45),
    ) {
        let papers = (0..count).map(paper).collect::<Result<Vec<_>, _>>()?;
        let items: Vec<_> = links.iter().map(|&(a, b)| (ReferenceId(a), ReferenceId(b), "link".into())).collect();
        let graph = network(&papers, &items);
        let valid: Vec<_> = links.iter().copied().filter(|&(a, b)| a != b && a < count && b < count).collect();
        prop_assert_eq!(graph.unresolved, links.len() - valid.len());
        let expected: BTreeSet<_> = valid.into_iter().collect();
        let actual: Vec<_> = graph.edges.iter().map(|e| (e.from.0, e.to.0)).collect();
        prop_assert_eq!(actual, expected.into_iter().collect::<Vec<_>>());
        prop_assert!(graph.edges.iter().all(|e| e.kind == Relation::ProjectLink));
    }

    #[test]
    fn new_pdf_columns_reset_every_pending_join(
        join in any::<bool>(), breaks in vec(prop::sample::select(vec![' ', '\n', '\r', '\u{ad}']), 0..14),
    ) {
        let mut flow = Flow::new(join);
        for (i, ch) in breaks.iter().enumerate() {
            prop_assert_eq!(flow.visit(i, *ch, Some('-'), || Some(*ch)), Segment::Skip);
        }
        prop_assert_eq!(flow.visit(breaks.len(), '\u{c}', Some('-'), || None), Segment::Append);
        prop_assert_eq!(flow.visit(breaks.len() + 1, 'x', Some('\u{c}'), || Some('x')), Segment::Append);
    }

    #[test]
    fn recognized_confidential_parameters_cannot_enter_public_link_cells(
        name in prop::sample::select(vec!["token", "apikey", "signature", "password", "sessionid"]),
        encoded in any::<u16>(), fragment in any::<bool>(),
    ) {
        let key: String = name.bytes().enumerate().map(|(i, c)| {
            if encoded & (1 << i) == 0 {
                char::from(c).to_ascii_uppercase().to_string()
            } else {
                format!("%{c:02x}")
            }
        }).collect();
        let prefix = if fragment { '#' } else { '?' };
        let link = format!("https://example.org/paper{prefix}id=7&{key}=sample");
        prop_assert!(has_credentials(&link));
        prop_assert!(!FieldSpec::new("Website", FieldKind::Url).accepts(&Cell::Value(link)));
    }
}
