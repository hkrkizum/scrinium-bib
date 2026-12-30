//! Import previews use a read-only connection. Each accepted bibliography and
//! its import provenance are committed together before copying attachments.
mod copies;
mod fields;
mod matching;
mod pdf;
pub(crate) use self::pdf::PdfReview;
mod resume;
mod target;
pub use self::fields::{Choice, Effect, Field, Selection, Selections, fill_missing};

use crate::{
    AttachmentRole, EditOutcome, Result, SqliteStore, StorageError, check_schema, insert_in,
    replace_in,
};
use reference_domain::{Bibliography, CitationKey, Reference, ReferenceId};
use reference_import::{Format, ImportedRecord, parse};
use rusqlite::{Connection, OpenFlags, TransactionBehavior, params};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

const CONFLICT: StorageError = StorageError::InvalidField(StorageError::STALE_IMPORT);

/// Conservative outcome of matching a single source row.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    /// No competing record or reserved key.
    New,
    /// Already imported or exactly identical.
    Existing,
    /// The same source identifier now contains a different record.
    Changed,
    /// Uncertain match, conflicting identifiers or repeated input.
    Ambiguous,
    /// Explicitly consolidated original. Never write without field approval.
    Merged,
    /// Already deleted. Never silently recreate it.
    Trashed,
    /// Incomplete bibliography.
    Invalid,
    /// The requested citation key is reserved.
    KeyConflict,
}

/// Decision confirmed by the user for one preview row.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    /// Ignore this row for now.
    Skip,
    /// Register a new work.
    Insert,
    /// Replace the displayed original, preserving the key.
    Update,
    /// Apply only explicitly selected fields on a verified match.
    Reconcile,
    /// Keep local edits and reconcile previously missing files.
    Keep,
    /// Explicitly register a separate publication using the proposed key.
    Separate,
}

/// One editable decision in a read-only preview.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewRow {
    /// Original record and structured fields.
    pub record: ImportedRecord,
    /// Match at preview time.
    pub status: Status,
    /// Current bibliography for comparison.
    pub existing: Option<Reference>,
    /// Proposed citation key.
    pub key: String,
    /// Unavailable or untrusted attachment paths.
    pub missing: usize,
    pdfs: Vec<Option<String>>,
    // Preserve the database match before in-file duplicate and key checks.
    matched: Status,
    merged: Option<(String, i64)>,
    verified: bool,
    associations: Option<String>,
    origin: String,
    fingerprint: String,
}

impl PreviewRow {
    /// Original citation key when a user-approved consolidation is still active.
    pub fn merged_from(&self) -> Option<&str> {
        self.merged.as_ref().map(|(key, _)| key.as_str())
    }
}

// Keep downloaded bytes immutable for the local confirmation pass. Applying
// an import must neither fetch again nor depend on a temporary file.
#[derive(Clone, Debug)]
enum Input {
    File(PathBuf),
    Download(Arc<[u8]>),
}

/// A source and its target snapshot. Changes invalidate confirmation.
#[derive(Clone, Debug)]
pub struct Preview {
    /// Records in input order.
    pub rows: Vec<PreviewRow>,
    target: target::Target,
    input: Input,
    format: Format,
    source: String,
    root: Option<PathBuf>,
    digest: String,
    key_template: String,
    pdf_template: String,
    retry: Option<resume::Continuation>,
}

/// Counters for a completed, cancelled or interrupted batch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    /// Local operation number.
    pub batch: i64,
    /// Display name chosen for the source library.
    pub source: String,
    /// Start time of the batch in SQLite UTC format.
    pub started: String,
    /// Input record count.
    pub total: usize,
    /// Newly registered works.
    pub added: usize,
    /// Existing works including approved changes.
    pub matched: usize,
    /// Approved replacements within the matched count.
    pub updated: usize,
    /// Records awaiting a decision.
    pub review: usize,
    /// Invalid records.
    pub failed: usize,
    /// Explicitly skipped rows, excluded from a subsequent resume.
    pub skipped: usize,
    /// Batch ended without finishing the reviewed file or its PDF copies.
    pub stopped: bool,
    /// Previous run whose unfinished rows were selected for this batch.
    pub resumed_from: Option<i64>,
    /// This run predates persisted cancellation and hash mismatch details.
    pub legacy: bool,
    /// Rows without a durable decision.
    pub pending: usize,
    /// Available managed files in the batch.
    pub attached: usize,
    /// Verified copies counted in attached without rereading a missing source.
    pub reused: usize,
    /// Unavailable or rejected file references.
    pub missing: usize,
    /// Hash mismatches within `missing`, unknown for legacy runs.
    pub mismatched: usize,
}

fn read_only(path: &Path) -> Result<Connection> {
    Ok(Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?)
}

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn format_name(format: Format) -> &'static str {
    match format {
        Format::Nbib => "nbib",
        Format::Ris => "ris",
        Format::EndNoteXml => "endnote",
        Format::BibTex => "bibtex",
    }
}

// EndNote encodes managed PDF filenames as internal-pdf://folder/name.pdf.
// Decode before the attachment boundary checks for path traversal.
fn attachment_path(input: &str) -> Option<PathBuf> {
    let Some(s) = input.strip_prefix("internal-pdf://") else {
        return Some(input.into());
    };
    let mut bytes = Vec::new();
    let mut iter = s.bytes();
    while let Some(b) = iter.next() {
        if b == b'%' {
            let a = char::from(iter.next()?).to_digit(16)?;
            let b = char::from(iter.next()?).to_digit(16)?;
            bytes.push((a * 16 + b) as u8);
        } else {
            bytes.push(b)
        }
    }
    Some(String::from_utf8(bytes).ok()?.into())
}

/// Parse, validate and compare without updating the source or destination.
pub fn preview(
    db: &Path,
    file: &Path,
    format: Format,
    source: &str,
    root: Option<&Path>,
) -> Result<Preview> {
    preview_named(db, file, format, source, root, "", "")
}

/// Plan names for missing keys and imported PDFs. Empty rules preserve the
/// legacy import behavior. Applying the plan reuses these exact rules.
pub fn preview_named(
    db: &Path,
    file: &Path,
    format: Format,
    source: &str,
    root: Option<&Path>,
    key_template: &str,
    pdf_template: &str,
) -> Result<Preview> {
    preview_input(
        db,
        Input::File(file.to_owned()),
        format,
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
    format: Format,
    source: &str,
    key_template: &str,
) -> Result<Preview> {
    preview_input(
        db,
        Input::Download(bytes.into()),
        format,
        source,
        None,
        key_template,
        "",
    )
}

fn preview_input(
    db: &Path,
    input: Input,
    format: Format,
    source: &str,
    root: Option<&Path>,
    key_template: &str,
    pdf_template: &str,
) -> Result<Preview> {
    if !key_template.is_empty() && !crate::naming::valid_key_template(key_template)
        || !pdf_template.is_empty() && !crate::naming::valid_pdf_template(pdf_template)
    {
        return Err(StorageError::InvalidField("naming template"));
    }
    if source.trim().is_empty() {
        return Err(StorageError::InvalidField("source"));
    }
    let contents;
    let bytes: &[u8] = match &input {
        Input::File(path) => {
            contents = fs::read(path)?;
            &contents
        }
        Input::Download(bytes) => bytes,
    };
    let mut records = parse(format, bytes)
        .map_err(|_| StorageError::InvalidField("import format or encoding"))?;
    if matches!(input, Input::Download(_)) {
        let error = StorageError::InvalidField("downloaded record");
        let [record] = records.as_mut_slice() else {
            return Err(error);
        };
        // Do not trust a provider-specific RIS ID to identify a different DOI.
        record.source_id = match format {
            Format::Ris => record.work.doi.as_deref().map(crate::index::doi),
            Format::Nbib => record.work.pmid.clone(),
            _ => None,
        };
        if record.source_id.as_deref().is_none_or(str::is_empty) {
            return Err(error);
        }
        record.attachments.clear();
    }
    let fingerprint = digest(bytes);
    let (target, mut conn) = target::Target::read(db)?;
    let mut seen = matching::Seen::in_file(&records);
    let mut rows = Vec::with_capacity(records.len());
    let mut records = records.into_iter();
    let mut checked = None;
    // Rollback-journal readers block a writer at COMMIT. Keep filesystem
    // checks outside each snapshot and release it between groups of records.
    while records.len() != 0 {
        let group = records
            .by_ref()
            .take(64)
            .map(|record| {
                let pdfs = record
                    .attachments
                    .iter()
                    .map(|v| pdf::fingerprint(root, v))
                    .collect();
                (record, pdfs)
            })
            .collect::<Vec<_>>();
        let tx = conn.transaction()?;
        let epoch = version(&tx)?;
        if checked != Some(epoch) {
            target.check(&tx)?;
            crate::migration::check_preview(&tx)?;
            checked = Some(epoch);
        }
        for (record, pdfs) in group {
            rows.push(seen.compare(&tx, record, format, source, pdfs, key_template)?);
        }
        tx.commit()?;
    }
    Ok(Preview {
        target,
        input,
        rows,
        format,
        source: source.into(),
        root: root.map(Path::to_owned),
        digest: fingerprint,
        key_template: key_template.into(),
        pdf_template: pdf_template.into(),
        retry: None,
    })
}

/// Most recent batches first. A missing line after interruption stays pending.
pub fn history(db: &Path) -> Result<Vec<Summary>> {
    history_on(&read_only(db)?)
}

fn history_on(conn: &Connection) -> Result<Vec<Summary>> {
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
    let mut q = conn.prepare(&format!(
        "SELECT r.batch,r.total,count(*) FILTER(WHERE decision='add'),
         count(*) FILTER(WHERE decision IN ('keep','update','merge-update')),
         count(*) FILTER(WHERE decision IN ('update','merge-update')),
         count(*) FILTER(WHERE decision='review'),count(*) FILTER(WHERE decision='fail'),
         coalesce(sum(attached),0),coalesce(sum(missing),0),
         count(*) FILTER(WHERE decision='skip'),p.parent,p.stopped,p.mismatched,r.source,r.started,{reused}
         FROM import_runs r LEFT JOIN import_lines l ON l.batch=r.batch
         LEFT JOIN {progress} p ON p.batch=r.batch
         GROUP BY r.batch ORDER BY r.batch DESC",
    ))?;
    Ok(q.query_map([], |r| {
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
    action: Action,
    partial: Option<&Bibliography>,
) -> Result<(&'static str, Option<ReferenceId>)> {
    match (r.status, action) {
        (Status::Invalid, Action::Skip) => Ok(("fail", None)),
        (
            Status::Ambiguous
            | Status::Changed
            | Status::Trashed
            | Status::KeyConflict
            | Status::Merged,
            Action::Skip,
        ) => Ok(("review", None)),
        (_, Action::Skip) => Ok(("skip", None)),
        (Status::New, Action::Insert)
        | (Status::KeyConflict | Status::Ambiguous | Status::Merged, Action::Separate) => {
            let key = CitationKey::new(&r.key).ok_or(CONFLICT)?;
            let id = insert_in(tx, &key, &r.record.work)?.ok_or(CONFLICT)?;
            Ok(("add", Some(id)))
        }
        (Status::Changed | Status::Existing, Action::Keep) => {
            Ok(("keep", Some(r.existing.as_ref().ok_or(CONFLICT)?.id)))
        }
        (Status::Changed, Action::Update) | (_, Action::Reconcile) => {
            let old = r.existing.as_ref().ok_or(CONFLICT)?;
            let work = if action == Action::Reconcile {
                partial.ok_or(CONFLICT)?
            } else {
                &r.record.work
            };
            if !matches!(replace_in(tx, old, work)?, EditOutcome::Updated) {
                return Err(CONFLICT);
            }
            // Preserve the donor's import identity. Applying chosen fields
            // must not silently bind subsequent imports to the survivor.
            let decision = if r.status == Status::Merged {
                "merge-update"
            } else {
                "update"
            };
            Ok((decision, Some(old.id)))
        }
        _ => Err(CONFLICT),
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
        let mut targets = std::collections::HashMap::new();
        for (index, (row, action)) in self.rows.iter().zip(actions).enumerate() {
            let writing = matches!(action, Action::Reconcile | Action::Update);
            if (writing || *action == Action::Keep)
                && let Some(existing) = &row.existing
                && let Some(other_writing) = targets.insert(existing.id, writing)
                && (other_writing || writing)
            {
                return Some(index);
            }
        }
        None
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
    plan.target.check_file(db)?;
    if actions.len() != plan.rows.len()
        || plan.conflicting_targets(actions).is_some()
        || fields.len() != actions.iter().filter(|a| **a == Action::Reconcile).count()
    {
        return Err(CONFLICT);
    }
    for (i, &action) in actions.iter().enumerate() {
        plan.position(i, action)?;
    }
    let mut partials = std::collections::BTreeMap::new();
    for (&index, fields) in fields {
        if actions.get(index) != Some(&Action::Reconcile) {
            return Err(CONFLICT);
        }
        let result = plan.rows.get(index).ok_or(CONFLICT)?.reconciled(fields)?;
        partials.insert(index, result);
    }
    // The preview was for an existing library. Never recreate a moved target.
    let writer = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    let mut store = SqliteStore::connect_checked(writer, false, |tx| plan.target.check(tx))?;
    let mut confirmation = Confirmation {
        target: &plan.target,
        version: version(&store.db)?,
        recheck: false,
    };
    let current = preview_input(
        db,
        plan.input.clone(),
        plan.format,
        &plan.source,
        plan.root.as_deref(),
        &plan.key_template,
        &plan.pdf_template,
    )?;
    if current.target != plan.target {
        return Err(StorageError::ImportTargetChanged);
    }
    let current = match plan.resumed_from() {
        Some(batch) => current.resume(batch)?,
        None => current,
    };
    if current.digest != plan.digest || current.retry != plan.retry {
        return Err(CONFLICT);
    }
    plan.check_pdfs(&current)?;
    if current.rows != plan.rows {
        return Err(CONFLICT);
    }
    drop(current);
    let tx = confirmation.reserve(&mut store.db)?;
    let batch = resume::start(&tx, plan)?;
    tx.commit()?;
    let mut stopped = false;
    for (n, (r, &action)) in plan.rows.iter().zip(actions).enumerate() {
        if cancel.load(Ordering::Relaxed) {
            stopped = true;
            break;
        }
        let position = plan.position(n, action)? as i64;
        let tx = confirmation.reserve(&mut store.db)?;
        if (confirmation.recheck && action != Action::Skip) || action == Action::Reconcile {
            matching::recheck(&tx, r, (action == Action::Separate).then_some(batch))?;
        }
        let (decision, id) = save(&tx, r, action, partials.get(&n))?;
        let work_id = id.map(|id| id.0);
        let files = id.filter(|_| decision != "merge-update");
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
        tx.commit()?;
        // data_version does not detect our own writes. A replacement can
        // create new matches, even a title/year pair absent from the input.
        if matches!(action, Action::Reconcile | Action::Update) {
            confirmation.recheck = true;
        }
        if let (Some(id), Some(root)) = (files, plan.root.as_ref()) {
            let mut completed = copies::Completed::default();
            let mut mismatched = 0i64;
            for (i, path) in r.record.attachments.iter().enumerate() {
                if cancel.load(Ordering::Relaxed) {
                    stopped = true;
                    break;
                }
                let role = if i == 0 {
                    AttachmentRole::Main
                } else {
                    AttachmentRole::Supplement
                };
                if let Some(relative) = attachment_path(path) {
                    crate::writers::yield_to_foreground(&store.db);
                    match store.import_attachment_named(
                        id,
                        root,
                        relative,
                        role,
                        Some(&PdfReview {
                            plan,
                            row: n,
                            slot: i,
                            cancel,
                        }),
                    ) {
                        Ok(item) => completed.add(i, item, plan.recheck_copy(n, i))?,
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
    history_on(&store.db)?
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
