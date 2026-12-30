use super::*;

#[test]
fn overlapping_groups_preserve_priority_without_retaining_every_pair() {
    let mut scan = Scan {
        groups: vec![vec![1, 2, 513], vec![2, 3, 513], (1..=512).collect()],
        i: 0,
        j: 1,
        seen: Default::default(),
    };
    for first in 1..=512 {
        for second in first + 1..=512 {
            assert_eq!(scan.next_ids(), Some([first, second]));
        }
    }
    assert!(scan.seen.len() <= 512, "retained {}", scan.seen.len());
    assert_eq!(scan.next_ids(), Some([2, 513]));
    assert_eq!(scan.next_ids(), Some([3, 513]));
    assert_eq!(scan.next_ids(), Some([1, 513]));
    assert_eq!(scan.next_ids(), None);
    assert!(scan.seen.len() <= 513);
}

#[test]
fn duplicate_preparation_needs_no_sqlite_sort_or_concatenated_group() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let mut store = SqliteStore::open(directory.path().join("large"))?;
    let tx = store.db.transaction()?;
    tx.execute_batch("WITH RECURSIVE nums(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM nums WHERE i < 4096)
    INSERT INTO works(citation_key,kind,title,year) SELECT 'k'||i,'report','Study',2000+i%3 FROM nums;")?;
    crate::migration::sync_index(&tx)?;
    tx.commit()?;
    let mut scan = store.duplicate_scan()?;
    assert_eq!(scan.group_len(), 1366);
    let pair = scan.next_pair(&mut store, &BTreeSet::new())?.ok_or(STALE)?;
    assert_eq!(pair.works().each_ref().map(|w| w.id.0), [1, 4]);
    for sql in SIGNALS {
        let mut stmt = store.db.prepare(sql)?;
        let mut rows = stmt.query([])?;
        while rows.next()?.is_some() {}
        drop(rows);
        assert_eq!(stmt.get_status(rusqlite::StatementStatus::Sort), 0);
    }
    Ok(())
}
