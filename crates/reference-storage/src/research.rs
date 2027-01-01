//! Project-local first-pass reviews. The latest event is the only membership
//! state. Rejoining starts unreviewed without dropping earlier observations.
use reference_application::{ResearchError, ResearchStore};
use reference_domain::{
    ReferenceId,
    project::ContentStamps,
    research::{
        Assessment, Decision, ProjectId, ProjectSpec, ReportId, ResearchAction, ResearchEvent,
        ResearchProject, ResearchRow,
    },
};
use rusqlite::{Connection, OptionalExtension, Row, Transaction};
use sha2::{Digest, Sha256};

use crate::{SqliteStore, StorageError, migration::check_schema};

pub(super) type Error = ResearchError<StorageError>;
pub(super) type Result<T> = std::result::Result<T, Error>;

pub(super) fn storage(error: impl Into<StorageError>) -> Error {
    Error::Storage(error.into())
}

pub(super) fn project_exists(db: &Connection, project: ProjectId) -> Result<()> {
    if db
        .prepare_cached("SELECT 1 FROM research_projects WHERE id=?1")
        .and_then(|mut sql| sql.exists([project.0]))
        .map_err(storage)?
    {
        Ok(())
    } else {
        Err(Error::NotFound)
    }
}

// Resolve the immutable token in the current transaction. Never fall back to
// a title, an import key, or a work number from the caller's library.
pub(super) fn require_active(db: &Connection, report: ReportId) -> Result<()> {
    if db
        .prepare_cached(
            "SELECT 1 FROM citation_ids c JOIN works w ON w.id=c.work_id
             WHERE c.token=?1 AND NOT EXISTS(SELECT 1 FROM trash WHERE work_id=w.id)",
        )
        .and_then(|mut sql| sql.exists([report.0]))
        .map_err(storage)?
    {
        Ok(())
    } else {
        Err(Error::NotFound)
    }
}

// Recheck inside the merge transaction, even when the pair was chosen before
// enrollment. A project may deliberately keep an excluded report in its ledger.
pub(super) fn ensure_detached(tx: &Transaction<'_>, work: ReferenceId) -> crate::Result<()> {
    let enrolled: bool = tx.query_row(
        "SELECT EXISTS(
            SELECT 1 FROM citation_ids c JOIN research_projects p
            WHERE c.work_id=?1 AND (
                SELECT action FROM research_events
                WHERE project_id=p.id AND token=c.token
                ORDER BY seq DESC LIMIT 1
            ) <> 'remove'
        )",
        [work.0],
        |row| row.get(0),
    )?;
    if enrolled {
        return Err(StorageError::ResearchMembership);
    }
    Ok(())
}

fn event(row: &Row<'_>) -> Result<ResearchEvent> {
    let raw: String = row.get("action").map_err(storage)?;
    let note: String = row.get("note").map_err(storage)?;
    let invalid = || storage(StorageError::InvalidField("research event"));
    let action = match raw.as_str() {
        "join" if note.is_empty() => ResearchAction::Joined,
        "remove" if note.is_empty() => ResearchAction::Removed,
        value => {
            let decision = match value {
                "include" => Decision::Include,
                "exclude" => Decision::Exclude,
                "hold" => Decision::Hold,
                _ => return Err(invalid()),
            };
            ResearchAction::Screened(Assessment::new(decision, &note).ok_or_else(invalid)?)
        }
    };
    Ok(ResearchEvent {
        project: ProjectId(row.get("project_id").map_err(storage)?),
        report: ReportId(row.get("token").map_err(storage)?),
        revision: row.get("seq").map_err(storage)?,
        recorded_at: row.get("recorded_at").map_err(storage)?,
        action,
    })
}

pub(super) fn latest(
    db: &Connection,
    project: ProjectId,
    report: ReportId,
) -> Result<Option<ResearchEvent>> {
    let mut sql = db
        .prepare_cached(
            "SELECT * FROM research_events WHERE project_id=?1 AND token=?2
             ORDER BY seq DESC LIMIT 1",
        )
        .map_err(storage)?;
    let mut rows = sql.query((project.0, report.0)).map_err(storage)?;
    rows.next().map_err(storage)?.map(event).transpose()
}

fn append(
    tx: &Transaction<'_>,
    project: ProjectId,
    report: ReportId,
    action: &str,
    note: &str,
) -> Result<ResearchEvent> {
    let mut sql = tx
        .prepare_cached(
            "INSERT INTO research_events(project_id,token,action,note) VALUES(?1,?2,?3,?4)
             RETURNING *",
        )
        .map_err(storage)?;
    let mut rows = sql
        .query((project.0, report.0, action, note))
        .map_err(storage)?;
    event(rows.next().map_err(storage)?.ok_or(Error::Conflict)?)
}

pub(super) fn write<T>(
    store: &mut SqliteStore,
    operation: impl FnOnce(&Transaction<'_>) -> Result<T>,
) -> Result<T> {
    let tx = crate::writers::foreground(&mut store.db).map_err(storage)?;
    check_schema(&tx, false).map_err(storage)?;
    let result = operation(&tx)?;
    tx.commit().map_err(storage)?;
    Ok(result)
}

pub(super) fn create_in(tx: &Transaction<'_>, spec: ProjectSpec) -> Result<ResearchProject> {
    let id = tx
        .query_row(
            "INSERT INTO research_projects(name,objective) VALUES(?1,?2)
                     ON CONFLICT(name) DO NOTHING RETURNING id",
            (spec.name(), spec.objective()),
            |row| row.get(0),
        )
        .optional()
        .map_err(storage)?
        .ok_or(Error::DuplicateName)?;
    Ok(ResearchProject {
        id: ProjectId(id),
        spec,
    })
}

pub(super) fn enroll_in(
    tx: &Transaction<'_>,
    project: ProjectId,
    reports: &[ReportId],
) -> Result<usize> {
    project_exists(tx, project)?;
    let mut count = 0;
    for &report in reports {
        require_active(tx, report)?;
        if latest(tx, project, report)?.is_none_or(|e| e.action == ResearchAction::Removed) {
            append(tx, project, report, "join", "")?;
            count += 1;
        }
    }
    Ok(count)
}

pub(super) fn project_row(row: &Row<'_>) -> crate::Result<ResearchProject> {
    let spec = ProjectSpec::new(&row.get::<_, String>(1)?, &row.get::<_, String>(2)?)
        .ok_or(StorageError::InvalidField("research project"))?;
    Ok(ResearchProject {
        id: ProjectId(row.get(0)?),
        spec,
    })
}

pub(super) fn members_in(
    db: &Connection,
    project: ProjectId,
    after: Option<ReportId>,
    limit: u32,
) -> Result<Vec<ResearchRow>> {
    // Token order supports keyset pagination over the project index. The
    // empty BLOB sorts before every valid token, including sixteen zeroes.
    let mut sql = db
        .prepare_cached(
            "SELECT e.*,w.id,w.title,w.year FROM research_events e
                 JOIN citation_ids c ON c.token=e.token
                 JOIN works w ON w.id=c.work_id
                 WHERE e.project_id=?1 AND e.token>?2 AND e.action!='remove'
                   AND e.seq=(SELECT max(seq) FROM research_events
                              WHERE project_id=?1 AND token=e.token)
                   AND NOT EXISTS(SELECT 1 FROM trash WHERE work_id=w.id)
                 ORDER BY e.token LIMIT ?3",
        )
        .map_err(storage)?;
    let start = after.as_ref().map_or(&[][..], |id| &id.0[..]);
    let mut rows = sql.query((project.0, start, limit)).map_err(storage)?;
    let mut result = Vec::new();
    while let Some(row) = rows.next().map_err(storage)? {
        result.push(ResearchRow {
            latest: event(row)?,
            work: ReferenceId(row.get("id").map_err(storage)?),
            title: row.get("title").map_err(storage)?,
            year: row.get("year").map_err(storage)?,
        });
    }
    Ok(result)
}

// Hash one canonical, ordered representation per report. Do not retain the
// abstracts in the project or confuse a new enrollment with an old one.
pub(super) fn content(db: &Connection, project: ProjectId) -> Result<ContentStamps> {
    let mut stamps = ContentStamps::new();
    // The full set matters. Filtering by the old IDs would hide new members.
    let mut sql = db.prepare_cached(
            "SELECT e.token, json_array(
                e.seq, (SELECT max(id) FROM review_decisions WHERE first=e.seq),
                w.citation_key, w.citation_label, w.kind, w.title, w.year,
                w.container_title, w.doi, d.pmid, d.abstract_text,
                (SELECT json_group_array(json_array(family, given_name, organization) ORDER BY position)
                 FROM authors WHERE work_id=w.id),
                (SELECT json_group_array(json_array(name, value, author) ORDER BY position)
                 FROM work_metadata WHERE work_id=w.id))
             FROM research_events e
             JOIN citation_ids c ON c.token=e.token
             JOIN works w ON w.id=c.work_id
             LEFT JOIN work_details d ON d.work_id=w.id
             WHERE e.project_id=?1 AND e.action!='remove'
               AND e.seq=(SELECT max(seq) FROM research_events WHERE project_id=?1 AND token=e.token)
               AND NOT EXISTS(SELECT 1 FROM trash WHERE work_id=w.id)"
    ).map_err(storage)?;
    let mut rows = sql.query([project.0]).map_err(storage)?;
    while let Some(row) = rows.next().map_err(storage)? {
        let report = ReportId(row.get(0).map_err(storage)?);
        let input: String = row.get(1).map_err(storage)?;
        stamps.insert(report, Sha256::digest(input.as_bytes()).into());
    }
    Ok(stamps)
}

pub(super) fn verify_content(
    db: &Connection,
    project: ProjectId,
    expected: &ContentStamps,
) -> Result<()> {
    if expected.is_empty() || content(db, project)? != *expected {
        return Err(Error::Conflict);
    }
    Ok(())
}

impl ResearchStore for SqliteStore {
    type Error = StorageError;

    fn create_project(&mut self, spec: ProjectSpec) -> Result<ResearchProject> {
        write(self, |tx| create_in(tx, spec))
    }

    fn projects(&self) -> crate::Result<Vec<ResearchProject>> {
        let mut sql = self
            .db
            .prepare("SELECT id,name,objective FROM research_projects ORDER BY name")?;
        let mut rows = sql.query([])?;
        let mut result = Vec::new();
        while let Some(row) = rows.next()? {
            result.push(project_row(row)?);
        }
        Ok(result)
    }

    fn enroll(&mut self, project: ProjectId, reports: &[ReportId]) -> Result<usize> {
        write(self, |tx| enroll_in(tx, project, reports))
    }

    fn members(
        &self,
        project: ProjectId,
        after: Option<ReportId>,
        limit: u32,
    ) -> Result<Vec<ResearchRow>> {
        if !(1..=500).contains(&limit) {
            return Err(Error::InvalidLimit);
        }
        let tx = self.db.unchecked_transaction().map_err(storage)?;
        project_exists(&tx, project)?;
        members_in(&tx, project, after, limit)
    }

    fn revise(
        &mut self,
        previous: &ResearchEvent,
        assessment: Option<&Assessment>,
    ) -> Result<ResearchEvent> {
        write(self, |tx| {
            let (project, report) = (previous.project, previous.report);
            require_active(tx, report)?;
            if previous.action == ResearchAction::Removed
                || latest(tx, project, report)?.as_ref() != Some(previous)
            {
                return Err(Error::Conflict);
            }
            let Some(assessment) = assessment else {
                return append(tx, project, report, "remove", "");
            };
            let action = match assessment.decision() {
                Decision::Include => "include",
                Decision::Exclude => "exclude",
                Decision::Hold => "hold",
            };
            append(tx, project, report, action, assessment.note())
        })
    }

    fn past_members(&self, project: ProjectId) -> Result<Vec<ReportId>> {
        let tx = self.db.unchecked_transaction().map_err(storage)?;
        project_exists(&tx, project)?;
        let mut sql = tx
            .prepare_cached(
                "SELECT e.token FROM research_events e
             JOIN citation_ids c ON c.token=e.token
             LEFT JOIN works w ON w.id=c.work_id
             LEFT JOIN trash t ON t.work_id=c.work_id
             WHERE e.project_id=?1 AND e.seq=(SELECT max(seq) FROM research_events
                WHERE project_id=?1 AND token=e.token)
             AND (e.action='remove' OR w.id IS NULL OR t.id IS NOT NULL)
             ORDER BY e.token",
            )
            .map_err(storage)?;
        sql.query_map([project.0], |r| r.get(0).map(ReportId))
            .map_err(storage)?
            .collect::<rusqlite::Result<_>>()
            .map_err(storage)
    }

    fn history(&self, project: ProjectId, report: ReportId) -> Result<Vec<ResearchEvent>> {
        let tx = self.db.unchecked_transaction().map_err(storage)?;
        project_exists(&tx, project)?;
        let mut sql = tx
            .prepare_cached(
                "SELECT * FROM research_events WHERE project_id=?1 AND token=?2 ORDER BY seq",
            )
            .map_err(storage)?;
        let mut rows = sql.query((project.0, report.0)).map_err(storage)?;
        let mut result = Vec::new();
        while let Some(row) = rows.next().map_err(storage)? {
            result.push(event(row)?);
        }
        Ok(result)
    }
}

impl SqliteStore {
    /// Find other active reports by words in their title, personal or
    /// collective authors, and permanent citation ID. Scan the narrow
    /// projection once, without loading abstracts or attachment contents.
    pub fn reference_targets(&self, member: &ResearchEvent, query: &str) -> Result<Vec<ReportId>> {
        let tx = self.db.unchecked_transaction().map_err(storage)?;
        require_active(&tx, member.report)?;
        if member.action == ResearchAction::Removed
            || latest(&tx, member.project, member.report)?.as_ref() != Some(member)
        {
            return Err(Error::Conflict);
        }
        let query = query.to_lowercase();
        let words = query.split_whitespace().collect::<Vec<_>>();
        let mut sql=tx.prepare_cached(
            "SELECT e.token, w.title,
              (SELECT group_concat(coalesce(organization, family || ' ' || given_name),' ')
               FROM authors WHERE work_id=w.id)
             FROM research_events e
             JOIN citation_ids c ON c.token=e.token
             JOIN works w ON w.id=c.work_id
             WHERE e.project_id=?1 AND e.token<>?2 AND e.action!='remove'
               AND e.seq=(SELECT max(seq) FROM research_events WHERE project_id=?1 AND token=e.token)
               AND NOT EXISTS(SELECT 1 FROM trash WHERE work_id=w.id)
             ORDER BY e.token"
        ).map_err(storage)?;
        let mut rows = sql
            .query((member.project.0, member.report.0))
            .map_err(storage)?;
        let mut hits = Vec::new();
        while let Some(row) = rows.next().map_err(storage)? {
            let report = ReportId(row.get(0).map_err(storage)?);
            if !words.is_empty() {
                let title: String = row.get(1).map_err(storage)?;
                let authors: Option<String> = row.get(2).map_err(storage)?;
                let text = format!(
                    "{} {} {}",
                    title,
                    authors.unwrap_or_default(),
                    report.citation_id()
                )
                .to_lowercase();
                if !words.iter().all(|word| text.contains(word)) {
                    continue;
                }
            }
            hits.push(report);
        }
        Ok(hits)
    }
}
