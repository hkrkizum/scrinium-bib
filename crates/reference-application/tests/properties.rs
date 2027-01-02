//! Compare application algorithms with deliberately simple independent models.
use proptest::{collection::vec, prelude::*};
use reference_application::{
    advanced::{Condition, FlatQuery, parse},
    duplicates::{Groups, Signal},
    identifiers::{doi, normalized, pmid},
};
use reference_domain::{Bibliography, ReferenceKind, identity::Evidence};
use std::collections::BTreeMap;

fn sample(title: &str, pair: (u8, u8)) -> Bibliography {
    Bibliography {
        kind: ReferenceKind::Report,
        title: title.into(),
        year: Some(2025),
        authors: vec![],
        container_title: None,
        doi: (pair.0 != 0).then(|| format!("10.1234/{}", pair.0)),
        pmid: (pair.1 != 0).then(|| format!("{:03}", pair.1)),
        abstract_text: None,
        metadata: vec![],
    }
}

proptest! {
    #[test]
    fn normalization_is_stable_for_unseen_unicode(text in ".{0,50}") {
        let key = normalized(&text);
        prop_assert_eq!(normalized(&key), key);
    }

    #[test]
    fn resolver_and_full_width_inputs_preserve_identifier_values(
        id in "[0-9]{1,14}",
        suffix in "[A-Za-z0-9]{1,14}",
    ) {
        let wide: String = id
            .bytes()
            .filter_map(|n| char::from_u32(0xff10 + u32::from(n - b'0')))
            .collect();
        prop_assert_eq!(pmid(&format!(" PMID: {wide} ")), id);
        prop_assert_eq!(
            doi(&format!("https://doi.org/10.1000/{suffix}")),
            format!("10.1000/{}", suffix.to_ascii_lowercase())
        );
    }

    #[test]
    fn conflict_veto_is_symmetric_even_when_another_identifier_agrees(
        a in (0u8..4, 0u8..4),
        b in (0u8..4, 0u8..4),
    ) {
        let compare = |a, b| {
            let x = sample("same", a);
            let y = sample("same", b);
            let identify = reference_application::identifiers::identity;
            Evidence::compare(&x, &y, &identify(&x), &identify(&y), normalized)
        };
        let evidence = compare(a, b);
        let conflict = |x, y| x != 0 && y != 0 && x != y;
        prop_assert_eq!(evidence, compare(b, a));
        prop_assert_eq!(
            evidence.mergeable(),
            !(conflict(a.0, b.0) || conflict(a.1, b.1))
        );
    }

    #[test]
    fn overlapping_duplicate_signals_emit_each_matching_pair_once(
        data in vec([0u8..6, 0u8..6, 0u8..6], 0..19),
        titles in any::<bool>(),
    ) {
        let mut groups = Groups::scan(titles, |signal, out| {
            let k = match signal {
                Signal::Doi => 0,
                Signal::Pmid => 1,
                Signal::TitleYear => 2,
            };
            let mut sets: BTreeMap<u8, Vec<i64>> = BTreeMap::new();
            for (i, item) in data.iter().enumerate() {
                if item[k] != 0 {
                    sets.entry(item[k]).or_default().push(i as i64);
                }
            }
            out.extend(sets.into_values().filter(|s| s.len() > 1));
            Ok::<_, proptest::test_runner::TestCaseError>(())
        })?;
        let mut actual = Vec::new();
        while let Some(pair) = groups.next_ids() {
            actual.push(pair);
        }
        actual.sort_unstable();
        let mut expected = Vec::new();
        for i in 0..data.len() {
            for j in i + 1..data.len() {
                if (0..if titles { 3 } else { 2 })
                    .any(|k| data[i][k] != 0 && data[i][k] == data[j][k])
                {
                    expected.push([i as i64, j as i64]);
                }
            }
        }
        prop_assert_eq!(actual, expected);
    }

    #[test]
    fn search_editor_round_trips_escaped_literals_and_negation(
        rows in vec((any::<bool>(), any::<bool>(), vec(prop_oneof![Just(' '), Just('('), Just(':'), Just('"'), Just('\\'), Just('/'), Just('x'), Just('\u{7814}')], 0..12)), 1..8),
        disjunction in any::<bool>(),
    ) {
        let q = FlatQuery {
            any: disjunction && rows.len() > 1,
            terms: rows
                .into_iter()
                .map(|(negated, author, chars)| Condition {
                    negated,
                    field: if author { "author" } else { "title" }.into(),
                    value: chars.into_iter().collect(),
                    regex: false,
                })
                .collect(),
        };
        let text = q.to_string();
        let restored = parse(&text)
            .map_err(|_| proptest::test_runner::TestCaseError::fail(format!("rejected {text:?}")))?
            .flat;
        prop_assert_eq!(restored, Some(q));
    }
}
