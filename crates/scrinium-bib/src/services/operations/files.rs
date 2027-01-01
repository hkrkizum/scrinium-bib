//! File commands return committed state separately from the next view snapshot.
pub(crate) mod plan;
use crate::i18n::{cleanup_warning, file_text as text};
use reference_domain::ReferenceId;
use reference_domain::attachment::AttachmentHealth as Health;
pub(crate) use reference_domain::attachment::{
    Attachment, AttachmentMatch as Match, AttachmentMode, AttachmentReview, AttachmentRole,
};
pub(crate) use reference_domain::attachment::{can_open, default_role, preferred_pdf};
use reference_storage::{AttachmentAudit, BackupReport, SqliteStore, StorageError};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

pub(crate) fn pdf_target(file: &Attachment, system: bool) -> (PathBuf, bool) {
    let external = system || crate::config::app().is_ok_and(|app| app.external_viewer);
    (file.path.clone(), external)
}

/// Resolve a row shortcut off the UI thread using the normal attachment checks.
pub(crate) fn row_pdf(db: &Path, id: ReferenceId) -> Option<(PathBuf, bool)> {
    // Fall back to the manager on lookup failure. It reports the precise load error.
    let items = SqliteStore::preview_attachments(db, id).ok()?;
    Some(pdf_target(preferred_pdf(&items)?, false))
}

/// The caller may inspect a proposal or send it back, never edit its evidence.
#[derive(Clone)]
pub(crate) struct RelinkReview(reference_storage::RelinkReview);

impl RelinkReview {
    pub(crate) fn original(&self) -> &Attachment {
        self.0.original()
    }
    pub(crate) fn damaged(&self) -> bool {
        self.0.damaged()
    }
    pub(crate) fn preserves_copy(&self) -> bool {
        self.0.preserves_copy()
    }
}

#[derive(Debug)]
pub(crate) enum FileFailure {
    Replaced,
    Busy,
    Unavailable,
}
impl FileFailure {
    pub(crate) fn is_busy(&self) -> bool {
        matches!(self, Self::Busy)
    }
}
impl From<StorageError> for FileFailure {
    fn from(error: StorageError) -> Self {
        match error {
            StorageError::AttachmentHashMismatch => Self::Replaced,
            e if e.is_busy() => Self::Busy,
            _ => Self::Unavailable,
        }
    }
}

pub(crate) enum Action {
    Load,
    Review,
    Audit(Option<PathBuf>),
    Repair(std::sync::Arc<reference_storage::AttachmentAudit>),
    Add(Vec<PathBuf>, AttachmentRole, AttachmentMode),
    AttachPdf(PathBuf),
    Relink(Attachment, PathBuf),
    Replace(RelinkReview),
    SavePrevious(RelinkReview, PathBuf),
    Remove(Attachment),
    Refresh(Attachment),
    Open(i64, bool),
}

#[derive(Default)]
pub(crate) struct Outcome {
    pub(crate) changed: bool,
    pub(crate) items: Option<Vec<Attachment>>,
    pub(crate) relink: Option<RelinkReview>,
    pub(crate) review: Option<Vec<AttachmentReview>>,
    pub(crate) audit: Option<Report>,
    pub(crate) message: String,
    pub(crate) open: Option<(PathBuf, bool)>,
}

pub(crate) fn snapshot(result: BackupReport, message: &'static str) -> Outcome {
    let message = format!(
        "{}   {} {}   {} {}   {} {}   {} {}",
        text(message),
        text("work"),
        result.works,
        text("managed"),
        result.managed,
        text("external"),
        result.external,
        text("missing"),
        result.missing
    );
    Outcome {
        message,
        ..Default::default()
    }
}

pub(crate) fn added_message(saved: usize, total: usize, busy: bool) -> String {
    let mut message = format!(
        "{} {}{}    {} {}{}",
        text("added"),
        saved,
        text("unit"),
        text("errors"),
        total - saved,
        text("unit")
    );
    if busy {
        message.push_str("    ");
        message.push_str(crate::i18n::label("database-busy"));
    }
    message
}

#[cfg(test)]
pub(crate) fn run(
    db: &Path,
    work: Option<ReferenceId>,
    action: Action,
) -> Result<Outcome, StorageError> {
    run_configured(db, work, action, &Default::default())
}

pub(crate) fn preferred_mode(settings: &crate::config::LibraryConfig) -> AttachmentMode {
    if settings.external_pdf {
        AttachmentMode::External
    } else {
        AttachmentMode::Managed
    }
}

pub(crate) fn run_configured(
    db: &Path,
    work: Option<ReferenceId>,
    action: Action,
    settings: &crate::config::LibraryConfig,
) -> Result<Outcome, StorageError> {
    if let Action::Load = action {
        let id = work.ok_or(StorageError::Attachment)?;
        return Ok(Outcome {
            items: Some(SqliteStore::preview_attachments(db, id)?),
            ..Default::default()
        });
    }
    if let Action::Audit(root) = action {
        return Ok(Outcome {
            audit: Some(Report::check(db, root)?),
            ..Default::default()
        });
    }
    let mut store = SqliteStore::open_existing(db)?;
    if let Action::Repair(plan) = action {
        let count = store.repair_external_links(&plan)?;
        return Ok(Outcome {
            changed: count > 0,
            items: work.and_then(|work| store.attachments(work).ok()),
            message: format!("{} {count}{}", text("audit-done"), text("unit")),
            ..Default::default()
        });
    }
    if let Action::Review = action {
        return Ok(Outcome {
            review: Some(store.attachment_review()?),
            ..Default::default()
        });
    }
    let id = work.ok_or(StorageError::Attachment)?;
    let cleanup = matches!(action, Action::Relink(..) | Action::Remove(_));
    let mut changed = true;
    let mut message = match action {
        Action::AttachPdf(path) => {
            // The full manager may have changed the work since the picker opened.
            let mut items = store.attachments(id)?;
            let role = default_role(&items);
            items.push(store.attach_named(
                id,
                path,
                role,
                preferred_mode(settings),
                &settings.pdf_template,
            )?);
            return Ok(Outcome {
                changed: true,
                items: Some(items),
                ..Default::default()
            });
        }
        Action::Add(paths, role, mode) => {
            let total = paths.len();
            let mut saved = 0;
            let mut busy = false;
            for path in paths {
                match store.attach_named(id, path, role, mode, &settings.pdf_template) {
                    Ok(_) => saved += 1,
                    Err(error) if error.is_busy() => {
                        // Avoid another SQLite timeout for every remaining file.
                        busy = true;
                        break;
                    }
                    // Report invalid or unreadable files in the batch counts.
                    Err(_) => {}
                }
            }
            changed = saved > 0;
            added_message(saved, total, busy)
        }
        Action::Relink(file, _) | Action::Refresh(file) | Action::Remove(file)
            if file.work_id != id =>
        {
            return Err(StorageError::Attachment);
        }
        Action::Relink(item, path) => {
            let review = store.review_relink(&item, path)?;
            if review.requires_confirmation() {
                return Ok(Outcome {
                    relink: Some(RelinkReview(review)),
                    ..Default::default()
                });
            }
            store.relink_reviewed(&review)?;
            text("updated").to_owned()
        }
        Action::Replace(review) | Action::SavePrevious(review, _)
            if review.original().work_id != id =>
        {
            return Err(StorageError::Attachment);
        }
        Action::Replace(review) => {
            store.relink_reviewed(&review.0)?;
            text(if review.preserves_copy() {
                "relink-preserved"
            } else {
                "updated"
            })
            .to_owned()
        }
        Action::SavePrevious(review, path) => {
            store.save_previous_pdf(&review.0, &path)?;
            changed = false;
            text("relink-saved").to_owned()
        }
        Action::Refresh(item) => {
            store.refresh_if_unchanged(&item)?;
            text("checked").to_owned()
        }
        Action::Remove(file) => {
            store.remove_attachment(&file)?;
            text("removed").to_owned()
        }
        Action::Open(item, system) => {
            let items = store.attachments(id)?;
            let file = items
                .iter()
                .find(|file| file.id == item && can_open(file))
                .ok_or(StorageError::Attachment)?;
            return Ok(Outcome {
                open: Some(pdf_target(file, system)),
                items: Some(items),
                ..Default::default()
            });
        }
        Action::Load | Action::Review | Action::Audit(_) | Action::Repair(_) => {
            return Err(StorageError::Snapshot);
        }
    };
    if cleanup {
        let warning = store
            .pending_attachment_cleanup()
            .map(cleanup_warning)
            .unwrap_or_else(|_| crate::i18n::label("cleanup-unreadable").to_owned());
        if !warning.is_empty() {
            message.push_str("    ");
            message.push_str(&warning);
        }
    }
    Ok(Outcome {
        changed,
        items: store.attachments(id).ok(),
        message,
        ..Default::default()
    })
}

pub(crate) const STATES: [(Health, &str); 4] = [
    (Health::Unavailable, "audit-unavailable"),
    (Health::Changed, "audit-changed"),
    (Health::Unresolved, "audit-unresolved"),
    (Health::Verified, "audit-verified"),
];

pub(crate) struct Report {
    audit: Arc<AttachmentAudit>,
    pub(crate) root: Option<PathBuf>,
    pub(crate) order: Vec<usize>,
    pub(crate) count: usize,
    pub(crate) summary: String,
}

impl Report {
    pub(crate) fn confirmed_repair(&self) -> Option<Action> {
        (self.count > 0).then(|| Action::Repair(self.audit.clone()))
    }

    pub(crate) fn entry(&self, index: usize) -> Option<&(AttachmentReview, Health, Match)> {
        self.audit.rows().get(*self.order.get(index)?)
    }

    pub(crate) fn check(db: &Path, root: Option<PathBuf>) -> Result<Self, StorageError> {
        let audit = SqliteStore::audit_attachments(db, root.as_deref())?;
        let stamp = time::OffsetDateTime::from_unix_timestamp(audit.checked_at())
            .map_err(|_| StorageError::Attachment)?;
        let mut summary = format!(
            "{} {} {:02}:{:02} UTC",
            text("audit-time"),
            stamp.date(),
            stamp.hour(),
            stamp.minute()
        );
        let mut order = Vec::with_capacity(audit.rows().len());
        for (status, label) in STATES {
            let before = order.len();
            order.extend(
                audit
                    .rows()
                    .iter()
                    .enumerate()
                    .filter_map(|(i, (_, state, _))| (*state == status).then_some(i)),
            );
            summary.push_str(&format!("    {} {}", text(label), order.len() - before));
        }
        // Confirmable rows first, then other problems, then verified files.
        order.sort_by_key(|i| !matches!(audit.rows()[*i].2, Match::Unique(_)));
        Ok(Self {
            count: audit.repairable(),
            audit: Arc::new(audit),
            root,
            order,
            summary,
        })
    }
}

pub(crate) fn execute(
    db: &Path,
    selected: Option<ReferenceId>,
    action: Action,
) -> Result<Outcome, FileFailure> {
    let settings = if matches!(action, Action::Add(..) | Action::AttachPdf(_)) {
        crate::config::library(db).map_err(|_| FileFailure::Unavailable)?
    } else {
        Default::default()
    };
    let repair = matches!(action, Action::Repair(_));
    let inline = matches!(action, Action::AttachPdf(_));
    let outcome = run_configured(db, selected, action, &settings)?;
    if outcome.changed {
        use crate::services::committed::Commit;
        match selected {
            Some(id) if !repair => Commit::Attachment(id),
            _ => Commit::RepairedLinks,
        }
        .announce(db);
        // Inline writes return their new list directly to the active editor.
        if !inline {
            crate::config::changes::attachments(db);
        }
    }
    Ok(outcome)
}
