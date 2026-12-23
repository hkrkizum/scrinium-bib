use super::*;
use crate::{SqliteStore, search};
use reference_application::{
    ListScope, PdfFilter, SearchFilter, SearchRequest, SortColumn::*, SortDirection::*,
};
use rusqlite::params;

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
