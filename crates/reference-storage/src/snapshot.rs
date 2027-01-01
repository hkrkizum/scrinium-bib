//! All parts of a research project come from the same SQLite read transaction.
use crate::{
    SqliteStore, StorageError,
    research::{Error, Result, content, members_in, project_row, storage},
    review::review_in,
    worksheet::{fields, observations, views},
};
use reference_application::ResearchSnapshotReader;
use reference_domain::{
    project::{ProjectData, ResearchSnapshot},
    research::{ProjectId, ReportId, ResearchRow},
};

impl ResearchSnapshotReader for SqliteStore {
    type Error = StorageError;

    fn external_generation(&self) -> Result<Option<i64>> {
        self.db
            .pragma_query_value(None, "data_version", |row| row.get(0))
            .map(Some)
            .map_err(storage)
    }

    fn current(
        &self,
        id: ProjectId,
        expected: &reference_domain::project::ContentStamps,
        visible: Option<&reference_domain::project::ProjectRevision>,
    ) -> Result<bool> {
        use reference_domain::worksheet::{FieldId, Revisions};
        let tx = self.db.unchecked_transaction().map_err(storage)?;
        crate::research::project_exists(&tx, id)?;
        if content(&tx, id)? != *expected {
            return Ok(false);
        }
        let Some(layout) = visible else {
            return Ok(true);
        };
        if layout.project != id || layout.content != *expected {
            return Ok(false);
        }
        let definitions = fields::read(&tx, id)?;
        if definitions != layout.fields || views::read(&tx, id, &definitions)? != layout.views {
            return Ok(false);
        }
        // Cleared cells and evidence-only changes have durable revisions too.
        let mut stmt=tx.prepare_cached("SELECT token,field_id,revision FROM research_observation_revisions WHERE project_id=?1").map_err(storage)?;
        let mut rows = stmt.query([id.0]).map_err(storage)?;
        let mut revisions = Revisions::new();
        while let Some(row) = rows.next().map_err(storage)? {
            let report = ReportId(row.get(0).map_err(storage)?);
            if expected.contains_key(&report) {
                revisions.insert(
                    (report, FieldId(row.get(1).map_err(storage)?)),
                    row.get(2).map_err(storage)?,
                );
            }
        }
        Ok(revisions == layout.revisions)
    }

    fn snapshot(&self, id: ProjectId) -> Result<ResearchSnapshot> {
        let tx = self.db.unchecked_transaction().map_err(storage)?;
        let project = {
            let mut sql = tx
                .prepare_cached("SELECT id,name,objective FROM research_projects WHERE id=?1")
                .map_err(storage)?;
            let mut rows = sql.query([id.0]).map_err(storage)?;
            project_row(rows.next().map_err(storage)?.ok_or(Error::NotFound)?).map_err(storage)?
        };
        let fields = fields::read(&tx, id)?;
        let mut rows: Vec<ResearchRow> = Vec::new();
        loop {
            let page = members_in(&tx, id, rows.last().map(|r| r.latest.report), 500)?;
            let done = page.len() < 500;
            rows.extend(page);
            if done {
                break;
            }
        }
        let reports = rows.iter().map(|r| r.latest.report).collect::<Vec<_>>();
        let (cells, revisions) = observations(&tx, id, &reports, &fields)?;
        let content = content(&tx, id)?;
        let review = review_in(&tx, id)?;
        let views = views::read(&tx, id, &fields)?;
        tx.commit().map_err(storage)?;
        ResearchSnapshot::new(ProjectData {
            project,
            rows,
            fields,
            views,
            cells,
            revisions,
            review,
            content,
        })
        .ok_or_else(|| storage(StorageError::InvalidField("research snapshot")))
    }
}

#[cfg(test)]
mod tests {
    use super::{Error, ResearchSnapshotReader, SqliteStore};
    use crate::research::verify_content;
    use reference_application::{Library, ResearchStore};
    use reference_domain::{
        Bibliography, ReferenceKind,
        research::{ProjectSpec, ReportId},
        worksheet::{Cell, Column, ViewKind, ViewSpec},
    };
    use rusqlite::functions::FunctionFlags;

    #[test]
    fn research_reader_never_reserves_a_writer_or_migrates()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("book");
        let mut db = SqliteStore::open(&path)?;
        for mode in ["delete", "wal"] {
            db.db.pragma_update(None, "journal_mode", mode)?;
            let guard = db
                .db
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let reader = SqliteStore::reader(&path)?;
            assert!(reader.db.is_readonly(rusqlite::MAIN_DB)?);
            assert!(Library::new(reader).research_projects()?.is_empty());
            drop(guard);
        }
        db.db.pragma_update(None, "user_version", 1)?;
        assert!(SqliteStore::reader(&path).is_err());
        assert_eq!(
            db.db
                .pragma_query_value(None, "user_version", |r| r.get::<_, i32>(0))?,
            1
        );
        Ok(())
    }

    #[test]
    fn writer_committing_during_a_read_cannot_mix_layout_and_observations()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("library");
        let mut reader = SqliteStore::open(&path)?;
        reader.db.pragma_update(None, "journal_mode", "WAL")?;
        let mut writer = Library::new(SqliteStore::open_existing(&path)?);
        writer.register(
            "one",
            &Bibliography {
                title: "Sleep".into(),
                kind: ReferenceKind::Book,
                authors: vec![],
                year: None,
                container_title: None,
                doi: None,
                pmid: None,
                abstract_text: None,
                metadata: vec![],
            },
        )?;
        let report = ReportId::of(&writer.list()?[0].citation_key).ok_or("report")?;
        let project = writer
            .start_research_project(
                ProjectSpec::new("Sleep", "").ok_or("spec")?,
                &[report],
                &[],
                &[ViewSpec::new("Worksheet", ViewKind::Table)],
            )?
            .id;
        let before = reader.snapshot(project)?;
        let event = before.rows[0].latest.clone();
        drop(writer);

        // Use a connection-local view to commit on the second connection
        // exactly when the first reads a layout, without waiting or racing.
        reader.db.create_scalar_function(
            "change_layout",
            1,
            FunctionFlags::SQLITE_UTF8,
            move |ctx| {
                let db = SqliteStore::open_existing(&path)
                    .map_err(|e| rusqlite::Error::UserFunctionError(Box::new(e)))?;
                let mut writer = Library::new(db);
                writer
                    .assign_theme(
                        project,
                        None,
                        "Theme",
                        std::slice::from_ref(&event),
                        "Sleep",
                        &Default::default(),
                    )
                    .map_err(|e| rusqlite::Error::UserFunctionError(Box::new(e)))?;
                ctx.get::<String>(0)
            },
        )?;
        reader.db.execute_batch(
            "CREATE TEMP VIEW research_views AS
             SELECT project_id,id,revision,change_layout(name) AS name,kind,filter,layout
             FROM main.research_views;",
        )?;
        assert_eq!(reader.snapshot(project)?, before);
        reader.db.execute_batch("DROP VIEW temp.research_views")?;
        let after = reader.snapshot(project)?;
        let theme = after.fields[0].id;
        assert!(
            after.views[0]
                .spec
                .columns
                .iter()
                .any(|(col, _)| *col == Column::Field(theme))
        );
        assert_eq!(after.cells[&(report, theme)], Cell::Value("Sleep".into()));
        verify_content(&reader.db, project, &before.content)?;
        assert!(reader.current(project, &before.content, None)?);
        assert!(!reader.current(project, &before.content, Some(&before.revision()))?);
        assert!(reader.current(project, &after.content, Some(&after.revision()))?);
        reader.revise(&before.rows[0].latest, None)?;
        assert!(matches!(
            verify_content(&reader.db, project, &before.content),
            Err(Error::Conflict)
        ));
        assert!(!reader.current(project, &before.content, None)?);
        reader.enroll(project, &[report])?;
        assert!(matches!(
            verify_content(&reader.db, project, &before.content),
            Err(Error::Conflict)
        ));
        Ok(())
    }
}

#[cfg(test)]
mod cell_refresh {
    use super::*;
    use reference_application::Library;
    use reference_domain::{
        research::ProjectSpec,
        worksheet::{Cell, FieldKind, FieldSpec, Observation},
    };
    use std::{path::Path, time::Instant};
    type Test<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

    fn seed(path: &Path, count: usize, mode: &str) -> Test<ProjectId> {
        let db = SqliteStore::open(path)?;
        db.db.pragma_update(None, "journal_mode", mode)?;
        let project = Library::new(db).start_research_project(
            ProjectSpec::new("Demo", "Sample").ok_or("spec")?,
            &[],
            &[FieldSpec::new("Note", FieldKind::Text)],
            &[],
        )?;
        let db = rusqlite::Connection::open(path)?;
        db.execute_batch("PRAGMA foreign_keys=ON; BEGIN")?;
        db.execute("WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM n WHERE x<?1) INSERT INTO works(citation_key,kind,title) SELECT 'key'||x,'report','Study '||x FROM n",[i64::try_from(count)?])?;
        db.execute(
            "INSERT INTO work_details(work_id,abstract_text) SELECT id,?1 FROM works",
            ["research sample ".repeat(64)],
        )?;
        db.execute_batch("INSERT INTO research_events(project_id,token,action,note) SELECT research_projects.id,citation_ids.token,'join','' FROM research_projects CROSS JOIN citation_ids; COMMIT;")?;
        Ok(project.id)
    }

    #[test]
    #[ignore = "timing comparison on synthetic projects"]
    fn benchmark_cell_refresh() -> Test {
        for incremental in [false, true] {
            for size in [1000, 10000] {
                let dir = tempfile::tempdir()?;
                let path = dir.path().join("research.sqlite3");
                let id = seed(&path, size, "delete")?;
                let mut lib = Library::new(SqliteStore::open_existing(&path)?);
                let book = lib.research_snapshot(id)?;
                let field = &book.fields[0];
                let mut session = reference_application::WorksheetSession::new(
                    SqliteStore::open_existing(&path)?,
                );
                let mut displayed = None;
                let mut times = Vec::new();
                for row in &book.rows[..21] {
                    let value = Cell::Value("example note".to_owned());
                    let t = Instant::now();
                    let next = if incremental {
                        session.save(
                            &row.latest,
                            field,
                            &Observation::default(),
                            value.clone(),
                            None,
                        )?;
                        session.refresh()?
                    } else {
                        lib.set_research_cell(
                            &row.latest,
                            field,
                            &Observation::default(),
                            value.clone(),
                        )?;
                        std::sync::Arc::new(lib.research_snapshot(id)?)
                    };
                    let elapsed = t.elapsed().as_micros();
                    assert_eq!(next.rows.len(), size);
                    assert_eq!(next.cells[&(row.latest.report, field.id)], value);
                    times.push(elapsed);
                    displayed = Some(next);
                }
                assert_eq!(displayed.as_deref(), Some(&lib.research_snapshot(id)?));
                let cold = times.remove(0);
                times.sort_unstable();
                println!(
                    "cell refresh incremental={incremental} n={size} first={cold}us warm p50={}us p95={}us",
                    times[9], times[18]
                );
            }
        }
        Ok(())
    }

    #[test]
    fn cell_session_matches_full_reads_including_external_changes_and_clears() -> Test {
        for mode in ["wal", "delete"] {
            let dir = tempfile::tempdir()?;
            let path = dir.path().join("worksheet");
            let project = seed(&path, 2, mode)?;
            let mut session =
                reference_application::WorksheetSession::new(SqliteStore::open_existing(&path)?);
            let mut other = Library::new(SqliteStore::open_existing(&path)?);
            let book = other.research_snapshot(project)?;
            let row = &book.rows[0].latest;
            let second = &book.rows[1].latest;
            let field = &book.fields[0];
            let mut previous = Observation::default();
            for (i, value) in [
                Cell::Missing,
                Cell::Empty,
                Cell::NotApplicable,
                Cell::Missing,
            ]
            .into_iter()
            .enumerate()
            {
                if i == 2 {
                    other.set_research_cell(
                        second,
                        field,
                        &Observation::default(),
                        Cell::Value("external".into()),
                    )?;
                }
                if i == 3 {
                    other.remove_report(second)?;
                }
                session.save(row, field, &previous, value, None)?;
                let incremental = session.refresh()?;
                assert_eq!(*incremental, other.research_snapshot(project)?);
                previous = other.research_observation(row, field)?;
            }
            assert!(
                session
                    .save(row, field, &Observation::default(), Cell::Empty, None)
                    .is_err()
            );
        }
        Ok(())
    }
}
