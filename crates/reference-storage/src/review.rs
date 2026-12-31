//! Search occurrences and second-pass decisions are append-only, even when
//! their enrollment is later removed. Never deduplicate by title or study.
use crate::{
    SqliteStore, StorageError,
    research::{Error, Result, latest, project_exists, require_active, storage, write},
};
use reference_application::ReviewStore;
use reference_domain::{
    research::{Decision, ProjectId, ReportId, ResearchAction, ResearchEvent},
    review::{Batch, FullAssessment, FullDecision, FullEvent, Record, Review, SearchSpec},
};
use rusqlite::{Connection, OptionalExtension, Row, params};
use std::collections::BTreeSet;

fn batches(db: &Connection, project: ProjectId) -> Result<Vec<Batch>> {
    let mut sources = db
        .prepare_cached("SELECT * FROM review_batches WHERE project_id=?1 ORDER BY id")
        .map_err(storage)?;
    let mut records = db
        .prepare_cached(
            "SELECT token,duplicate FROM review_records WHERE batch_id=?1 ORDER BY ordinal",
        )
        .map_err(storage)?;
    let mut rows = sources.query([project.0]).map_err(storage)?;
    let mut result = Vec::new();
    while let Some(row) = rows.next().map_err(storage)? {
        let id = row.get("id").map_err(storage)?;
        let spec = SearchSpec {
            source: row.get("source").map_err(storage)?,
            query: row.get("query").map_err(storage)?,
            date: row.get("date").map_err(storage)?,
            target: row.get("target").map_err(storage)?,
            method: row.get("method").map_err(storage)?,
            model: row.get("model").map_err(storage)?,
            index_version: row.get("index_version").map_err(storage)?,
            duplicate_reason: row.get("duplicate_reason").map_err(storage)?,
        };
        let occurrences = records
            .query_map([id], |r| {
                Ok(Record {
                    report: ReportId(r.get(0)?),
                    duplicate: r.get(1)?,
                })
            })
            .map_err(storage)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(storage)?;
        if !spec.valid(occurrences.iter().any(|r| r.duplicate)) {
            return Err(storage(StorageError::InvalidField("review batch")));
        }
        result.push(Batch {
            id,
            recorded_at: row.get("recorded_at").map_err(storage)?,
            spec,
            records: occurrences,
        });
    }
    Ok(result)
}

fn event(row: &Row<'_>, report: ReportId) -> Result<FullEvent> {
    let invalid = || storage(StorageError::InvalidField("review decision"));
    let raw: String = row.get("decision").map_err(storage)?;
    let value = FullAssessment {
        decision: match raw.as_str() {
            "include" => FullDecision::Include,
            "exclude" => FullDecision::Exclude,
            "hold" => FullDecision::Hold,
            "unavailable" => FullDecision::Unavailable,
            _ => return Err(invalid()),
        },
        reason: row.get("reason").map_err(storage)?,
        note: row.get("note").map_err(storage)?,
        study: row.get("study").map_err(storage)?,
    };
    if !value.valid() {
        return Err(invalid());
    }
    Ok(FullEvent {
        revision: row.get("id").map_err(storage)?,
        recorded_at: row.get("recorded_at").map_err(storage)?,
        first: row.get("first").map_err(storage)?,
        report,
        value,
    })
}

fn identify(db: &Connection, project: ProjectId, reports: &[ReportId]) -> Result<Vec<Record>> {
    if reports.is_empty() {
        return Ok(Vec::new());
    }
    // A repeat is project-local and includes earlier hits in the same batch.
    let mut seen = db
        .prepare_cached(
            "SELECT r.token FROM review_batches b JOIN review_records r ON r.batch_id=b.id
         WHERE b.project_id=?1",
        )
        .and_then(|mut q| {
            q.query_map([project.0], |row| row.get(0).map(ReportId))?
                .collect::<rusqlite::Result<BTreeSet<_>>>()
        })
        .map_err(storage)?;
    let mut records = Vec::with_capacity(reports.len());
    for &report in reports {
        require_active(db, report)?;
        if latest(db, project, report)?.is_none_or(|e| e.action == ResearchAction::Removed) {
            return Err(Error::NotFound);
        }
        records.push(Record {
            report,
            duplicate: !seen.insert(report),
        });
    }
    Ok(records)
}

pub(super) fn review_in(db: &Connection, project: ProjectId) -> Result<Review> {
    let batches = batches(db, project)?;
    let mut sql = db
        .prepare_cached(
            "SELECT d.*,e.token FROM research_events e JOIN review_decisions d ON d.first=e.seq
             WHERE e.project_id=?1 ORDER BY d.id",
        )
        .map_err(storage)?;
    let mut rows = sql.query([project.0]).map_err(storage)?;
    let mut history = Vec::new();
    while let Some(row) = rows.next().map_err(storage)? {
        history.push(event(row, ReportId(row.get("token").map_err(storage)?))?);
    }
    Ok(Review { batches, history })
}

impl ReviewStore for SqliteStore {
    fn review(&self, project: ProjectId) -> Result<Review> {
        let tx = self.db.unchecked_transaction().map_err(storage)?;
        project_exists(&tx, project)?;
        review_in(&tx, project)
    }

    fn record_batch(
        &mut self,
        project: ProjectId,
        spec: &SearchSpec,
        reports: &[ReportId],
    ) -> Result<Batch> {
        write(self, |tx| {
            project_exists(tx, project)?;
            let records = identify(tx, project, reports)?;
            if !spec.valid(records.iter().any(|r| r.duplicate)) {
                return Err(Error::InvalidValue);
            }
            let (id, recorded_at) = tx
                .query_row(
                    "INSERT INTO review_batches(project_id,source,query,date,target,method,model,
                         index_version,duplicate_reason) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)
                 RETURNING id,recorded_at",
                    params![
                        project.0,
                        spec.source,
                        spec.query,
                        spec.date,
                        spec.target,
                        spec.method,
                        spec.model,
                        spec.index_version,
                        spec.duplicate_reason
                    ],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .map_err(storage)?;
            let mut insert=tx.prepare_cached(
                "INSERT INTO review_records(batch_id,ordinal,token,duplicate) VALUES(?1,?2,?3,?4)"
            ).map_err(storage)?;
            for (i, record) in records.iter().enumerate() {
                insert
                    .execute((id, i as i64, record.report.0, record.duplicate))
                    .map_err(storage)?;
            }
            Ok(Batch {
                id,
                recorded_at,
                spec: spec.clone(),
                records,
            })
        })
    }

    fn screen_full(
        &mut self,
        first: &ResearchEvent,
        expected: Option<i64>,
        value: &FullAssessment,
    ) -> Result<FullEvent> {
        write(self, |tx| {
            require_active(tx, first.report)?;
            if latest(tx, first.project, first.report)?.as_ref() != Some(first) {
                return Err(Error::Conflict);
            }
            if !matches!(&first.action,ResearchAction::Screened(a) if a.decision()==Decision::Include)
                || !value.valid()
            {
                return Err(Error::InvalidValue);
            }
            let current = tx
                .query_row(
                    "SELECT id FROM review_decisions WHERE first=?1 ORDER BY id DESC LIMIT 1",
                    [first.revision],
                    |row| row.get::<_, i64>(0),
                )
                .optional()
                .map_err(storage)?;
            if current != expected {
                return Err(Error::Conflict);
            }
            let action = match value.decision {
                FullDecision::Include => "include",
                FullDecision::Exclude => "exclude",
                FullDecision::Hold => "hold",
                FullDecision::Unavailable => "unavailable",
            };
            let mut sql = tx
                .prepare_cached(
                    "INSERT INTO review_decisions(first,decision,reason,note,study)
                 VALUES(?1,?2,?3,?4,?5) RETURNING *",
                )
                .map_err(storage)?;
            let mut rows = sql
                .query(params![
                    first.revision,
                    action,
                    value.reason,
                    value.note,
                    value.study
                ])
                .map_err(storage)?;
            event(
                rows.next().map_err(storage)?.ok_or(Error::Conflict)?,
                first.report,
            )
        })
    }
}
