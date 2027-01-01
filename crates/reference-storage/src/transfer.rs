//! Import previews use a read-only connection. Each accepted bibliography and
//! its import provenance are committed together before copying attachments.
mod accession;
mod copies;
mod fields;
mod matching;
mod pdf;
mod plan;
mod resume;
mod target;

pub use self::accession::{Accession, next_accession};
pub use self::plan::{Action, Preview, PreviewRow, Status};
pub use self::resume::PendingIndex;
use self::{
    pdf::attachment_path,
    plan::{CONFLICT, Input, digest},
    target::read_only,
};
pub use reference_domain::reconcile::{Choice, Effect, Field, Selection, fill_missing};

use crate::{
    AttachmentRole, Result, SqliteStore, StorageError,
    migration::check_schema,
    records::{insert_in, replace_in},
};
use reference_application::EditOutcome;
pub use reference_application::transfer::Format;
use reference_application::transfer::{self as policy, ImportedRecord, Parser, Reviewed};
use reference_domain::{
    ReferenceId,
    transfer::{Decision, FileAction, file_action},
};
use rusqlite::{Connection, OpenFlags, TransactionBehavior, params};
use std::{
    fs,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

pub use reference_application::transfer::{Selections, Summary};

/// Parse, validate and compare without updating the source or destination.
pub fn preview(
    db: &Path,
    file: &Path,
    parser: Parser,
    source: &str,
    root: Option<&Path>,
) -> Result<Preview> {
    preview_named(db, file, parser, source, root, "", "")
}

/// Plan names for missing keys and imported PDFs. Empty rules preserve the
/// legacy import behavior. Applying the plan reuses these exact rules.
pub fn preview_named(
    db: &Path,
    file: &Path,
    parser: Parser,
    source: &str,
    root: Option<&Path>,
    key_template: &str,
    pdf_template: &str,
) -> Result<Preview> {
    preview_input(
        db,
        Input::File(file.to_owned()),
        parser,
        source,
        root,
        key_template,
        pdf_template,
    )
}

/// Compare one downloaded RIS or NBIB record. Only its bibliographic data is
/// eligible for import. External attachment locations stay in the raw record.
pub fn preview_download(
    db: &Path,
    bytes: Vec<u8>,
    parser: Parser,
    source: &str,
    key_template: &str,
) -> Result<Preview> {
    preview_input(
        db,
        Input::Download(bytes.into()),
        parser,
        source,
        None,
        key_template,
        "",
    )
}

fn preview_input(
    db: &Path,
    input: Input,
    parser: Parser,
    source: &str,
    root: Option<&Path>,
    key_template: &str,
    pdf_template: &str,
) -> Result<Preview> {
    if !key_template.is_empty() && !reference_application::naming::valid_key_template(key_template)
        || !pdf_template.is_empty()
            && !reference_application::naming::valid_pdf_template(pdf_template)
    {
        return Err(StorageError::InvalidField("naming template"));
    }
    if source.trim().is_empty() {
        return Err(StorageError::InvalidField("source"));
    }
    let cancel = AtomicBool::new(false);
    let (fingerprint, records) = parse_input(&input, parser, &cancel)?;
    let (target, mut conn) = target::Target::read(db)?;
    let mut plan = Preview {
        target,
        input,
        rows: Vec::new(),
        parser,
        source: source.into(),
        root: root.map(Path::to_owned),
        digest: fingerprint,
        key_template: key_template.into(),
        pdf_template: pdf_template.into(),
        retry: None,
        approvals: Default::default(),
    };
    let mut rows = Vec::with_capacity(records.len());
    compare_input(&mut conn, &plan, records, &cancel, |_, row| {
        rows.push(row);
        Ok(())
    })?;
    plan.rows = rows;
    Ok(plan)
}

fn checking(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        return Err(StorageError::ImportCancelled);
    }
    Ok(())
}

fn parse_input(
    input: &Input,
    parser: Parser,
    cancel: &AtomicBool,
) -> Result<(String, Vec<ImportedRecord>)> {
    checking(cancel)?;
    let contents;
    let bytes: &[u8] = match input {
        Input::File(path) => {
            contents = fs::read(path)?;
            &contents
        }
        Input::Download(bytes) => bytes,
    };
    checking(cancel)?;
    let mut records = parser
        .records(bytes)
        .map_err(|_| StorageError::InvalidField("import format or encoding"))?;
    if matches!(input, Input::Download(_)) {
        parser
            .restrict_download(&mut records)
            .ok_or(StorageError::InvalidField("downloaded record"))?;
    }
    checking(cancel)?;
    Ok((digest(bytes), records))
}

// Consume hydrated rows in small groups. Confirmation can drop each row
// immediately instead of retaining a second full set of local matches.
fn compare_input(
    conn: &mut Connection,
    plan: &Preview,
    records: Vec<ImportedRecord>,
    cancel: &AtomicBool,
    mut accept: impl FnMut(usize, PreviewRow) -> Result<()>,
) -> Result<()> {
    let mut seen = reference_application::transfer::matching::Seen::in_file(&records);
    let mut index = 0;
    let mut records = records.into_iter();
    let mut checked = None;
    // Rollback-journal readers block a writer at COMMIT. Keep filesystem
    // checks outside each snapshot and release it between groups of records.
    while records.len() != 0 {
        checking(cancel)?;
        let group = records
            .by_ref()
            .take(64)
            .map(|record| {
                let pdfs = record
                    .attachments
                    .iter()
                    .map(|v| pdf::fingerprint(plan.root.as_deref(), v, cancel))
                    .collect();
                (record, pdfs)
            })
            .collect::<Vec<_>>();
        checking(cancel)?;
        let tx = conn.transaction()?;
        let epoch = version(&tx)?;
        if checked != Some(epoch) {
            plan.target.check(&tx)?;
            crate::migration::check_preview(&tx)?;
            checked = Some(epoch);
        }
        for (record, pdfs) in group {
            checking(cancel)?;
            accept(
                index,
                matching::compare(
                    &mut seen,
                    &tx,
                    record,
                    plan.parser.format,
                    &plan.source,
                    pdfs,
                    &plan.key_template,
                )?,
            )?;
            index += 1;
        }
        tx.commit()?;
    }
    checking(cancel)
}

fn confirm_input(db: &Path, plan: &Preview, cancel: &AtomicBool) -> Result<()> {
    let (fingerprint, records) = parse_input(&plan.input, plan.parser, cancel)?;
    if fingerprint != plan.digest {
        return Err(CONFLICT);
    }
    let (target, mut conn) = target::Target::read(db)?;
    if target != plan.target {
        return Err(StorageError::ImportTargetChanged);
    }
    let Some(batch) = plan.resumed_from() else {
        if records.len() != plan.rows.len() {
            return Err(CONFLICT);
        }
        return compare_input(&mut conn, plan, records, cancel, |index, row| {
            plan.check_row(index, &row)
        });
    };
    // Resume needs all original positions to match the approved PDF receipts.
    let mut rows = Vec::with_capacity(records.len());
    compare_input(&mut conn, plan, records, cancel, |_, row| {
        rows.push(row);
        Ok(())
    })?;
    let current = Preview {
        rows,
        target,
        input: plan.input.clone(),
        parser: plan.parser,
        source: plan.source.clone(),
        root: plan.root.clone(),
        digest: fingerprint,
        key_template: plan.key_template.clone(),
        pdf_template: plan.pdf_template.clone(),
        retry: None,
        approvals: Default::default(),
    }
    .resume(batch)?;
    if current.retry != plan.retry || current.rows.len() != plan.rows.len() {
        return Err(CONFLICT);
    }
    for (index, row) in current.rows.iter().enumerate() {
        checking(cancel)?;
        plan.check_row(index, row)?;
    }
    Ok(())
}

/// Most recent batches first. A missing line after interruption stays pending.
pub fn history(db: &Path) -> Result<Vec<Summary>> {
    history_on(&read_only(db)?, None)
}

fn history_on(conn: &Connection, batch: Option<i64>) -> Result<Vec<Summary>> {
    let held = if copies::held_installed(conn)? {
        "coalesce((SELECT count FROM scrinium_import_held h WHERE h.batch=r.batch),0)"
    } else {
        "0"
    };
    let reused = if copies::installed(conn)? {
        "(SELECT count(*) FROM scrinium_import_copies c WHERE c.batch=r.batch AND c.reused=1)"
    } else {
        "0"
    };
    let progress = if resume::installed(conn)? {
        "scrinium_import_progress"
    } else {
        "(SELECT NULL AS batch,NULL AS parent,NULL AS stopped,NULL AS mismatched WHERE 0)"
    };
    let scope = if batch.is_some() {
        "WHERE r.batch=?1"
    } else {
        ""
    };
    let mut q = conn.prepare(&format!(
        "SELECT r.batch,r.total,count(*) FILTER(WHERE decision='add'),
         count(*) FILTER(WHERE decision IN ('keep','update','merge-update')),
         count(*) FILTER(WHERE decision IN ('update','merge-update')),
         count(*) FILTER(WHERE decision='review'),count(*) FILTER(WHERE decision='fail'),
         coalesce(sum(attached),0),coalesce(sum(missing),0),
         count(*) FILTER(WHERE decision='skip'),p.parent,p.stopped,p.mismatched,r.source,r.started,{reused},{held}
         FROM import_runs r LEFT JOIN import_lines l ON l.batch=r.batch
         LEFT JOIN {progress} p ON p.batch=r.batch
         {scope} GROUP BY r.batch ORDER BY r.batch DESC",
    ))?;
    Ok(q.query_map(rusqlite::params_from_iter(batch), |r| {
        let mut s = Summary {
            batch: r.get(0)?,
            source: r.get(13)?,
            started: r.get(14)?,
            total: r.get::<_, u32>(1)? as usize,
            added: r.get::<_, u32>(2)? as usize,
            matched: r.get::<_, u32>(3)? as usize,
            updated: r.get::<_, u32>(4)? as usize,
            review: r.get::<_, u32>(5)? as usize,
            failed: r.get::<_, u32>(6)? as usize,
            attached: r.get::<_, u32>(7)? as usize,
            reused: r.get::<_, u32>(15)? as usize,
            missing: r.get::<_, u32>(8)? as usize,
            skipped: r.get::<_, u32>(9)? as usize,
            resumed_from: r.get(10)?,
            stopped: r.get::<_, Option<bool>>(11)?.unwrap_or(false),
            legacy: r.get::<_, Option<bool>>(11)?.is_none(),
            mismatched: r.get::<_, Option<u32>>(12)?.unwrap_or_default() as usize,
            held: r.get::<_, u32>(16)? as usize,
            pending: 0,
        };
        s.pending = s
            .total
            .saturating_sub(s.added + s.matched + s.review + s.failed + s.skipped);
        Ok(s)
    })?
    .collect::<rusqlite::Result<_>>()?)
}

fn save(
    tx: &rusqlite::Transaction<'_>,
    r: &PreviewRow,
    decision: Decision,
    partial: Option<&reference_domain::Bibliography>,
    template: &str,
) -> Result<(&'static str, Option<ReferenceId>)> {
    match decision {
        Decision::Fail => Ok(("fail", None)),
        Decision::Review => Ok(("review", None)),
        Decision::Skip => Ok(("skip", None)),
        Decision::Add => {
            let key = r
                .record
                .registration_key(&r.key, template)
                .ok_or(CONFLICT)?;
            let id = insert_in(tx, &key, &r.record.work)?.ok_or(CONFLICT)?;
            Ok(("add", Some(id)))
        }
        Decision::Keep => Ok(("keep", Some(r.existing.as_ref().ok_or(CONFLICT)?.id))),
        Decision::Update | Decision::MergeUpdate => {
            let old = r.existing.as_ref().ok_or(CONFLICT)?;
            let work = partial.unwrap_or(&r.record.work);
            if !matches!(replace_in(tx, old, work)?, EditOutcome::Updated) {
                return Err(CONFLICT);
            }
            let decision = if decision == Decision::MergeUpdate {
                "merge-update"
            } else {
                "update"
            };
            Ok((decision, Some(old.id)))
        }
    }
}

fn version(db: &Connection) -> Result<i64> {
    Ok(db.pragma_query_value(None, "data_version", |row| row.get(0))?)
}

// Observe external commits on the connection that will save each row. A
// change can affect any remaining decision, so keep rechecking through EOF.
struct Confirmation<'p> {
    target: &'p target::Target,
    version: i64,
    recheck: bool,
}

impl Confirmation<'_> {
    fn reserve<'a>(&mut self, db: &'a mut Connection) -> Result<rusqlite::Transaction<'a>> {
        crate::writers::yield_to_foreground(db);
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        self.target.check(&tx)?;
        check_schema(&tx, false)?;
        let current = version(&tx)?;
        if current != self.version {
            crate::migration::check_preview(&tx)?;
            self.version = current;
            self.recheck = true;
        }
        Ok(tx)
    }
}

/// Confirm the exact preview. Cancellation is checked between durable records.
/// Retry by previewing the file again, retaining already committed works.
pub fn apply(
    db: &Path,
    plan: &Preview,
    actions: &[Action],
    cancel: &AtomicBool,
    progress: impl Fn(usize),
) -> Result<Summary> {
    apply_with_fields(db, plan, actions, &Selections::new(), cancel, progress)
}

impl Preview {
    /// Find another decision that could address a work already being updated.
    pub fn conflicting_targets(&self, actions: &[Action]) -> Option<usize> {
        policy::conflicting_targets(
            self.rows
                .iter()
                .zip(actions)
                .map(|(row, &action)| (row.existing.as_ref().map(|r| r.id), action)),
        )
    }
}

/// Validate field choices and overlapping writes before publishing a batch.
/// Only `Action::Reconcile` accepts entries in `fields`.
pub fn apply_with_fields(
    db: &Path,
    plan: &Preview,
    actions: &[Action],
    fields: &Selections,
    cancel: &AtomicBool,
    progress: impl Fn(usize),
) -> Result<Summary> {
    apply_tracked(db, plan, actions, fields, cancel, progress, |_| {})
}

/// As with apply_with_fields, notifying once after the first committed
/// indexable work, even if a later row or attachment fails. The persisted
/// receipt remains available across a crash before notification.
pub fn apply_tracked(
    db: &Path,
    plan: &Preview,
    actions: &[Action],
    fields: &Selections,
    cancel: &AtomicBool,
    progress: impl Fn(usize),
    committed: impl FnOnce(i64),
) -> Result<Summary> {
    // An already paused retry still records its position in the existing
    // continuation chain. Validate that parent and its source before doing so.
    let paused = AtomicBool::new(false);
    let review_cancel = if plan.resumed_from().is_some() && cancel.load(Ordering::Relaxed) {
        &paused
    } else {
        cancel
    };
    checking(review_cancel)?;
    let mut notify = Some(committed);
    plan.target.check_file(db)?;
    if plan.conflicting_targets(actions).is_some() {
        return Err(CONFLICT);
    }
    let partials = policy::prepare(
        plan.rows.iter().enumerate().map(|(index, row)| Reviewed {
            status: row.status,
            existing: row.existing.as_ref(),
            incoming: &row.record.work,
            verified: row.verified,
            files_only: plan.pdf_retry(index),
        }),
        actions,
        fields,
    )
    .ok_or(CONFLICT)?;
    // The preview was for an existing library. Never recreate a moved target.
    let writer = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    let mut store = SqliteStore::connect_checked(writer, false, |tx| plan.target.check(tx))?;
    let mut confirmation = Confirmation {
        target: &plan.target,
        version: version(&store.db)?,
        recheck: false,
    };
    confirm_input(db, plan, review_cancel)?;
    checking(review_cancel)?;
    let tx = confirmation.reserve(&mut store.db)?;
    let batch = resume::start(&tx, plan)?;
    resume::prepare_index(&tx)?;
    tx.commit()?;
    let mut stopped = false;
    for (n, (r, &action)) in plan.rows.iter().zip(actions).enumerate() {
        if cancel.load(Ordering::Relaxed) {
            stopped = true;
            break;
        }
        let position = plan.position(n)? as i64;
        let disposition = r
            .status
            .decision(action, r.verified, plan.pdf_retry(n))
            .ok_or(CONFLICT)?;
        let tx = confirmation.reserve(&mut store.db)?;
        if (confirmation.recheck && action != Action::Skip) || action == Action::Reconcile {
            matching::recheck(&tx, r, (action == Action::Separate).then_some(batch))?;
        }
        let (decision, id) = save(&tx, r, disposition, partials.get(&n), &plan.key_template)?;
        let work_id = id.map(|id| id.0);
        let files = id.filter(|_| disposition.imports_files());
        let expected = if files.is_some() {
            r.record.attachments.len()
        } else {
            0
        };
        tx.execute("INSERT INTO import_lines(batch,position,work_id,origin,fingerprint,original,decision,missing)
        VALUES(?1,?2,?3,?4,?5,CASE WHEN NOT EXISTS (
            SELECT 1 FROM import_lines WHERE work_id=?3 AND fingerprint=?5 AND original IS NOT NULL
        ) THEN ?6 END,?7,?8)",
            params![batch,position,work_id,r.origin,r.fingerprint,id.map(|_|&r.record.raw),decision,expected as i64])?;
        let changed = disposition.changes_index(expected > 0 && plan.root.is_some());
        if changed {
            resume::mark_index(&tx, batch)?;
        }
        tx.commit()?;
        if changed && let Some(signal) = notify.take() {
            signal(batch);
        }
        // data_version does not detect our own writes. A replacement can
        // create new matches, even a title/year pair absent from the input.
        if action.writes_existing() {
            confirmation.recheck = true;
        }
        if let (Some(id), Some(root)) = (files, plan.root.as_ref()) {
            let mut completed = copies::Completed::default();
            let mut mismatched = 0i64;
            let mut held = 0i64;
            let expected_work = match action {
                Action::Keep => &r.existing.as_ref().ok_or(CONFLICT)?.bibliography,
                Action::Reconcile => partials.get(&n).ok_or(CONFLICT)?,
                _ => &r.record.work,
            };
            let confirm_work = |tx: &rusqlite::Transaction<'_>| {
                plan.target.check(tx)?;
                if version(tx)? != confirmation.version
                    && crate::records::read_records(tx, "WHERE w.id=?1", "w.id", [id.0])?
                        .first()
                        .is_none_or(|current| current.bibliography != *expected_work)
                {
                    return Err(CONFLICT);
                }
                // A copy can commit before the final line counts do.
                resume::mark_index(tx, batch)
            };
            for (i, path) in r.record.attachments.iter().enumerate() {
                if cancel.load(Ordering::Relaxed) {
                    stopped = true;
                    break;
                }
                let verify_only = match file_action(
                    r.identifier_conflict(),
                    r.pdfs.get(i).is_some_and(Option::is_some),
                    plan.prior_copy(n, i).is_some(),
                    plan.attachment_approved(n, i),
                ) {
                    FileAction::Hold => {
                        held += 1;
                        continue;
                    }
                    FileAction::Unavailable => continue,
                    FileAction::Copy => false,
                    FileAction::Verify => true,
                };
                let role = AttachmentRole::imported(i);
                if let Some(relative) = attachment_path(path) {
                    let reused = plan.recheck_copy(n, i);
                    crate::writers::yield_to_foreground(&store.db);
                    match store.import_attachment_named(
                        id,
                        root,
                        relative,
                        role,
                        Some(&crate::attachments::Approval {
                            approved: r.pdfs.get(i).ok_or(CONFLICT)?.as_deref(),
                            prior: plan.prior_copy(n, i),
                            verify_only,
                            check_target: &confirm_work,
                            record_copy: &|tx, receipt| {
                                copies::published(tx, batch, position, i, receipt, reused)
                            },
                            row: n,
                            slot: i,
                            template: &plan.pdf_template,
                            cancel,
                        }),
                    ) {
                        Ok(item) => completed.add(i, item, reused)?,
                        Err(StorageError::AttachmentHashMismatch) => mismatched += 1,
                        // Invalid or unavailable PDFs stay in the missing count.
                        Err(StorageError::Attachment | StorageError::Backup(_)) => {}
                        Err(error) => return Err(error),
                    }
                }
            }
            if expected > 0 {
                crate::writers::yield_to_foreground(&store.db);
                let attached = completed.count();
                stopped |= cancel.load(Ordering::Relaxed) && expected > attached;
                let tx = confirmation.reserve(&mut store.db)?;
                completed.record(&tx, batch, position, expected)?;
                tx.execute(
                    "UPDATE import_lines SET attached=?3,missing=?4 WHERE batch=?1 AND position=?2",
                    params![
                        batch,
                        position,
                        attached as i64,
                        (expected - attached) as i64
                    ],
                )?;
                if held > 0 {
                    copies::record_held(&tx, batch, held)?;
                }
                if mismatched > 0 {
                    tx.execute("UPDATE scrinium_import_progress SET mismatched=mismatched+?2 WHERE batch=?1",params![batch,mismatched])?;
                }
                tx.commit()?;
            }
        }
        progress(n + 1);
    }
    if !stopped {
        let tx = confirmation.reserve(&mut store.db)?;
        tx.execute(
            "UPDATE scrinium_import_progress SET stopped=0 WHERE batch=?1",
            [batch],
        )?;
        tx.commit()?;
    }
    plan.target.check_file(db)?;
    history_on(&store.db, Some(batch))?
        .into_iter()
        .find(|s| s.batch == batch)
        .ok_or(CONFLICT)
}

/// Return the latest source record for comparison with local edits.
pub fn original(db: &Path, id: ReferenceId) -> Result<Option<String>> {
    use rusqlite::OptionalExtension;
    Ok(read_only(db)?
        .query_row(
            "SELECT original FROM import_lines WHERE work_id=?1 AND original IS NOT NULL
             AND fingerprint=(SELECT fingerprint FROM import_lines WHERE work_id=?1
                 ORDER BY batch DESC,position DESC LIMIT 1) LIMIT 1",
            [id.0],
            |r| r.get(0),
        )
        .optional()?)
}
