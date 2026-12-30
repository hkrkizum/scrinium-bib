use super::*;
use crate::{SqliteStore, search};
use reference_application::{
    ListScope, PdfFilter, SearchFilter, SearchRequest, SortColumn::*, SortDirection::*,
};
use rusqlite::{Connection, params};

fn request(column: SortColumn, direction: SortDirection) -> SearchRequest<'static> {
    SearchRequest {
        filter: SearchFilter::TitleContains(""),
        sort: SearchSort::Column(column, direction),
        offset: 0,
        limit: 50,
        generation: 1,
    }
}

#[test]
fn whole_library_scans_are_index_ordered_in_both_directions() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut store = SqliteStore::open(dir.path().join("library"))?;
    let tx = store.db.transaction()?;
    tx.execute_batch("WITH RECURSIVE nums(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM nums WHERE i < 4096)
            INSERT INTO works(citation_key,kind,title,year) SELECT 'k'||i,'report','Study',2000 FROM nums;
            INSERT INTO labels(kind,name) VALUES('tag','Z'),('tag','A'),('collection','B');
            INSERT INTO work_labels(work_id,label_id) VALUES(1,1),(1,2),(2,2),(2,3),(3,3);
            INSERT INTO authors VALUES(1,0,'Doe','Jo',NULL);
            INSERT INTO work_metadata(work_id,position,name,value,author) VALUES
               (1,0,'volume','1',0),(1,1,'volume','S-10',NULL),(1,2,'volume','A',NULL),
               (2,0,'volume','S-3',NULL),(3,0,'volume','S-03',NULL);
            INSERT INTO work_details(work_id,pmid) VALUES(1,'0002'),(2,'2'),(3,'10'),(4,'A010');
            INSERT INTO attachments(work_id,role,mode,name,origin) VALUES
               (2,'main','managed','missing.pdf','missing.pdf');
            INSERT INTO attachments(work_id,role,mode,name,path,sha256) VALUES
               (1,'main','external','main.pdf','main.pdf',hex(zeroblob(32))),
               (1,'other','external','other.pdf','other.pdf',hex(zeroblob(32))),
               (3,'supplement','external','sup.pdf','sup.pdf',hex(zeroblob(32)));")?;
    for col in [
        Year,
        Title,
        Lead,
        Publication,
        Type,
        Key,
        Doi,
        Pmid,
        Tag,
        Volume,
        Issue,
        Pages,
        Pdf,
    ] {
        for direction in [Ascending, Descending] {
            let req = request(col, direction);
            let plan = search::matched(&tx, req, ListScope::Active(None), PdfFilter::All)?;
            let (sql, _) = plan.list_sql(req);
            let steps = tx
                .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?
                .query_map(params![plan.term, plan.label_id, -1], |row| {
                    row.get::<_, String>(3)
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            assert!(
                steps
                    .iter()
                    .all(|s| !s.contains("TEMP B-TREE") && !s.contains("CORRELATED")),
                "{col:?} {direction:?} {steps:?}"
            );
            // Compare every ID with the scalar expressions used for filtered pages.
            let ids = tx
                .prepare(&sql)?
                .query_map(params![plan.term, plan.label_id, -1], |r| {
                    r.get::<_, i64>(0)
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let expected = tx
                .prepare(&format!(
                    "SELECT w.id FROM works w ORDER BY {}",
                    order(req.sort, true)
                ))?
                .query_map([], |r| r.get::<_, i64>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            assert_eq!(ids, expected, "{col:?} {direction:?}");
        }
    }
    Ok(())
}

#[test]
fn repeated_sorts_see_local_and_external_writes_without_leaking_temporary_keys() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library");
    let mut store = SqliteStore::open(&path)?;
    store.db.execute_batch("WITH RECURSIVE nums(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM nums WHERE i < 4096)
            INSERT INTO works(citation_key,kind,title,year) SELECT 'k'||i,'report','Study',2000 FROM nums;
            INSERT INTO labels(kind,name) VALUES('tag','A'),('tag','B');
            INSERT INTO work_labels(work_id,label_id) VALUES(1,1),(2,2);")?;
    let first = |db: &mut Connection, column, direction| -> Result<i64> {
        let tx = db.transaction()?;
        let req = request(column, direction);
        let plan = search::matched(&tx, req, ListScope::Active(None), PdfFilter::All)?;
        let (sql, _) = plan.list_sql(req);
        let id = tx.query_row(&sql, params![plan.term, plan.label_id, 1], |r| r.get(0))?;
        tx.commit()?;
        Ok(id)
    };
    assert_eq!(first(&mut store.db, Tag, Ascending)?, 1);
    let writes = store.db.total_changes();
    assert_eq!(first(&mut store.db, Tag, Descending)?, 2);
    assert_eq!(writes, store.db.total_changes());
    {
        let tx = store.db.transaction()?;
        tx.execute("DELETE FROM work_labels", [])?;
        search::matched(
            &tx,
            request(Tag, Ascending),
            ListScope::Active(None),
            PdfFilter::All,
        )?;
        tx.rollback()?;
    }
    assert_eq!(first(&mut store.db, Tag, Descending)?, 2);
    let other = Connection::open(&path)?;
    other.execute("UPDATE labels SET name='C' WHERE id=1", [])?;
    assert_eq!(first(&mut store.db, Tag, Ascending)?, 2);
    store
        .db
        .execute("UPDATE labels SET name='D' WHERE id=2", [])?;
    assert_eq!(first(&mut store.db, Tag, Ascending)?, 1);
    other.execute(
        "INSERT INTO work_details(work_id,pmid) VALUES(1,'00010'), (2,'2')",
        [],
    )?;
    assert_eq!(first(&mut store.db, Pmid, Ascending)?, 2);
    other.execute(
        "UPDATE work_details SET pmid='123456789012345678901' WHERE work_id=2",
        [],
    )?;
    assert_eq!(first(&mut store.db, Pmid, Ascending)?, 1);
    assert!(
        !other
            .prepare("SELECT 1 FROM sqlite_schema WHERE name LIKE 'grid_sort_%'")?
            .exists([])?
    );
    Ok(())
}

#[test]
fn locating_the_first_sortable_field_does_not_scan_abstract_metadata() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let store = SqliteStore::open(dir.path().join("library"))?;
    let plan: String = store.db.query_row(
        "EXPLAIN QUERY PLAN SELECT 1 FROM work_metadata WHERE author IS NULL
         AND name=?1",
        ["issue"],
        |row| row.get(3),
    )?;
    assert!(plan.contains("metadata_name"), "{plan}");
    Ok(())
}

#[test]
fn repeated_combined_orders_reuse_only_the_current_snapshot() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library");
    let mut store = SqliteStore::open(&path)?;
    store.db.execute_batch(
        "WITH RECURSIVE nums(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM nums WHERE i < 4096)
         INSERT INTO works(citation_key,kind,title,year)
         SELECT 'k'||i, 'report', CASE i WHEN 1 THEN 'B' WHEN 2 THEN 'A' ELSE 'C' END,
                CASE i WHEN 3 THEN 2001 ELSE 2000 END FROM nums;
         INSERT INTO labels(kind,name) VALUES('tag','Alpha');
         INSERT INTO work_labels(work_id,label_id) VALUES(4,1);",
    )?;
    let first = |db: &mut Connection, rules: &[(SortColumn, SortDirection)]| -> Result<Vec<i64>> {
        let tx = db.transaction()?;
        let mut req = request(Year, Descending);
        req.sort =
            SearchSort::from_rules(rules).ok_or(crate::StorageError::InvalidField("sort"))?;
        let plan = search::matched(&tx, req, ListScope::Active(None), PdfFilter::All)?;
        let (sql, _) = plan.list_sql(req);
        let steps = tx
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?
            .query_map(params![plan.term, plan.label_id, 3], |row| {
                row.get::<_, String>(3)
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        assert!(
            steps.iter().all(|step| !step.contains("TEMP B-TREE")),
            "{steps:?}"
        );
        let ids = tx
            .prepare(&sql)?
            .query_map(params![plan.term, plan.label_id, 3], |row| row.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        tx.commit()?;
        Ok(ids)
    };
    let order = [(Year, Descending), (Title, Ascending)];
    assert_eq!(first(&mut store.db, &order)?, [3, 2, 1]);
    let writes = store.db.total_changes();
    assert_eq!(first(&mut store.db, &order)?, [3, 2, 1]);
    assert_eq!(store.db.total_changes(), writes);
    assert_eq!(
        first(&mut store.db, &[(Year, Descending), (Title, Descending)])?,
        [3, 4, 5]
    );
    assert_eq!(
        first(&mut store.db, &[(Title, Ascending), (Year, Descending)])?,
        [2, 1, 3]
    );
    // Swapping between the single-key and combined caches must never reuse
    // a table from a different ordering, even with a shared first column.
    assert_eq!(first(&mut store.db, &[(Tag, Ascending)])?, [4, 1, 2]);
    assert_eq!(
        first(&mut store.db, &[(Tag, Ascending), (Year, Descending)])?,
        [4, 3, 1]
    );
    assert_eq!(first(&mut store.db, &order)?, [3, 2, 1]);
    store
        .db
        .execute("UPDATE works SET year=2010 WHERE id=1", [])?;
    assert_eq!(first(&mut store.db, &order)?, [1, 3, 2]);
    let other = Connection::open(&path)?;
    other.execute("UPDATE works SET title='AA' WHERE id=2", [])?;
    other.execute("UPDATE works SET title='A' WHERE id=4", [])?;
    assert_eq!(first(&mut store.db, &order)?, [1, 3, 4]);
    other.execute("INSERT INTO trash(work_id) VALUES(3)", [])?;
    assert_eq!(first(&mut store.db, &order)?, [1, 4, 2]);
    // The read-only batch and paged paths must select the same rows as
    // the cached list, including ties across the middle of a page.
    use reference_application::{ListStore, ReferenceSearch};
    let mut req = request(Year, Descending);
    req.sort = SearchSort::from_rules(&SortColumn::ALL.map(|c| (c, Ascending)))
        .ok_or(crate::StorageError::InvalidField("sort"))?;
    req.limit = 4096;
    let expected = SqliteStore::read_batch_index(&path, req, None, PdfFilter::All)?
        .ok_or(crate::StorageError::InvalidField("batch"))?
        .ids;
    assert_eq!(expected.len(), 4095);
    assert_eq!(
        store.list_index(req, ListScope::Active(None))?.ids,
        expected
    );
    req.limit = 50;
    req.offset = 2000;
    let page = store.search(req)?;
    assert_eq!(page.total, 4095);
    assert_eq!(
        page.records.iter().map(|work| work.id).collect::<Vec<_>>(),
        expected[2000..2050]
    );
    Ok(())
}

#[test]
fn first_large_sort_only_builds_the_requested_direction() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut store = SqliteStore::open(dir.path().join("library"))?;
    let tx = store.db.transaction()?;
    tx.execute_batch(
        "WITH RECURSIVE nums(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM nums WHERE i < 2048)
        INSERT INTO works(citation_key,kind,title) SELECT 'k'||i,'report','Study' FROM nums;
        INSERT INTO work_details(work_id,pmid) VALUES(1,'3'),(2,'14');",
    )?;
    for (dir, count) in [(Descending, 1), (Descending, 1), (Ascending, 2)] {
        projection(&tx, SearchSort::Column(Pmid, dir))?;
        let indexes: i32 = tx.query_row("SELECT count(*) FROM temp.sqlite_schema WHERE type='index' AND tbl_name='grid_sort_keys'", [], |row| row.get(0))?;
        assert_eq!(indexes, count);
    }
    Ok(())
}
