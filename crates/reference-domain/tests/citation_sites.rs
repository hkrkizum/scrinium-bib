use reference_domain::citation_sites::plan;

#[test]
fn moving_a_group_changes_first_use_without_renumbering_or_losing_locators()
-> Result<(), &'static str> {
    let sites = plan(
        [
            (87, vec![(7, "5"), (3, "9")]),
            (12, vec![(7, "14")]),
            (50, vec![(2, "3"), (3, "10")]),
        ],
        |item| item.0,
    )
    .ok_or("valid document")?;
    assert_eq!(sites.groups[1], [(7, "14")]);
    assert_eq!(sites.groups[2], [(2, "3"), (3, "10")]);
    assert_eq!(sites.first_use, [(7, "5"), (3, "9"), (2, "3")]);
    Ok(())
}

#[test]
fn ambiguous_destinations_and_repeated_members_are_refused() {
    for sites in [
        vec![(0, vec![1])],
        vec![(1, vec![])],
        vec![(4, vec![1]), (8, vec![2]), (4, vec![3])],
        vec![(1, vec![3]), (2, vec![3, 4, 3])],
    ] {
        assert!(plan(sites, |id| *id).is_none());
    }
}
