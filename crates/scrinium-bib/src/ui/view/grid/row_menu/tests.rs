use super::*;
use reference_domain::ReferenceKind;

fn page() -> (Table, Target) {
    let id = ReferenceId(51);
    let mut data = Table {
        ready: true,
        paged: true,
        ids: (1..=60).map(ReferenceId).collect(),
        visible: 50..54,
        ..Table::default()
    };
    replace_row(&mut data, id, None);
    let hit = Target::new(4, 50, &data.window.rows()[0]);
    (data, hit)
}

fn replace_row(data: &mut Table, id: ReferenceId, trash: Option<TrashEntry>) {
    let row = ListRow {
        id,
        key: "paper".into(),
        title: "Topic".into(),
        kind: ReferenceKind::Book,
        pdf: ListPdf::None,
        year: String::new(),
        author: String::new(),
        container: String::new(),
        volume: String::new(),
        issue: String::new(),
        pages: String::new(),
        doi: String::new(),
        pmid: String::new(),
        labels: vec![],
        trash,
    };
    let mut ids = data.ids.clone();
    ids[50] = id;
    data.window = Default::default();
    assert!(data.window.merge(
        &ids,
        50..51,
        reference_application::ListChunk {
            rows: vec![row],
            revision: (1, 0)
        }
    ));
}

#[test]
fn stale_row_menus_cannot_act_on_cached_or_replaced_rows() {
    let (mut data, hit) = page();
    assert_eq!(
        hit.row(&data, 4, false).map(|r| r.id),
        Some(ReferenceId(51))
    );
    assert!(hit.row(&data, 5, false).is_none());
    assert!(hit.row(&data, 4, true).is_none());
    data.ids.swap(50, 51);
    assert!(hit.row(&data, 4, false).is_none());
    data.ids.swap(50, 51);
    data.visible = 0..4;
    assert!(hit.row(&data, 4, false).is_none());
    data.visible = 50..54;
    data.ready = false;
    assert!(hit.row(&data, 4, false).is_none());
    data.ready = true;
    replace_row(&mut data, ReferenceId(52), None);
    assert!(hit.row(&data, 4, false).is_none());
}

#[test]
fn right_click_cites_a_selection_only_when_it_contains_the_target() {
    let (mut data, hit) = page();
    data.picks.pick(&data.ids, 52, false, false);
    data.picks.pick(&data.ids, 51, false, true);
    assert_eq!(hit.citations(&data), [ReferenceId(51)]);
    assert_eq!(data.picks.ids(), [ReferenceId(53), ReferenceId(52)]);
    data.picks.pick(&data.ids, 50, false, true);
    assert_eq!(
        hit.citations(&data),
        [ReferenceId(53), ReferenceId(52), ReferenceId(51)]
    );
    assert_eq!(hit.citations(&data), data.picks.ids());
}

#[test]
fn move_needs_confirmation_and_restore_needs_the_same_receipt() {
    let (mut data, hit) = page();
    data.picks.pick(&data.ids, 52, false, false);
    assert!(hit.confirmed(None, None).is_none());
    assert!(hit.confirmed(Some(0), None).is_none());
    assert!(hit.confirmed(Some(1), Some(hit.id)).is_none());
    assert!(
        matches!(hit.confirmed(Some(1), Some(ReferenceId(53))), Some(Command::MoveToTrash(ids)) if ids == [hit.id])
    );
    let session = reference_domain::TrashSession::default();
    let receipt = session.issue(hit.id, 3);
    replace_row(&mut data, hit.id, Some(receipt));
    let trashed = Target::new(4, 50, &data.window.rows()[0]);
    assert!(trashed.confirmed(Some(1), None).is_none());
    assert_eq!(
        trashed.row(&data, 4, true).and_then(|row| row.trash),
        Some(receipt)
    );
    replace_row(&mut data, hit.id, Some(session.issue(hit.id, 4)));
    assert!(trashed.row(&data, 4, true).is_none());
}
