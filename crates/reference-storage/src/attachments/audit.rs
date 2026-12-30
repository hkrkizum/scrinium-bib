//! Explicit, read-only file checks. Never hash files during table rendering.
use std::{
    collections::HashMap,
    fs,
    path::{Component, Path, PathBuf},
};

use rusqlite::{Connection, OpenFlags, params};

use super::{
    paths::{is_link, library_path, local_entry, local_path, managed_dir, staging_dir, text},
    records::{AttachmentMode, AttachmentReview, load, require_active},
    staging::{checked_pdf, digest},
};
use crate::StorageError::Attachment as Invalid;
use crate::{Result, SqliteStore, migration::check_schema};

/// File status at the time of an explicit check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttachmentHealth {
    /// File contents match the digest in the library.
    Verified,
    /// Imported without a resolved file.
    Unresolved,
    /// No safe readable regular file at the recorded location.
    Unavailable,
    /// Readable file with different contents.
    Changed,
}

/// Result of a search for a missing external file in a user-selected folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AttachmentMatch {
    /// No search requested or the association is ineligible for batch repair.
    NotSearched,
    /// No matching file found.
    Absent,
    /// More than one file has the expected digest.
    Ambiguous,
    /// Exactly one safe PDF matches the recorded SHA-256.
    Unique(PathBuf),
}

type Row = (AttachmentReview, AttachmentHealth, AttachmentMatch);

/// Immutable review of a single library, with optional proposed relinks.
#[derive(Debug)]
pub struct AttachmentAudit {
    database: PathBuf,
    root: Option<PathBuf>,
    rows: Vec<Row>,
    checked_at: i64,
}

impl AttachmentAudit {
    /// Associations, their status and the evidence for any proposed action.
    pub fn rows(&self) -> &[(AttachmentReview, AttachmentHealth, AttachmentMatch)] {
        &self.rows
    }

    /// Completion time as UTC seconds since the Unix epoch.
    pub fn checked_at(&self) -> i64 {
        self.checked_at
    }

    /// Number of active external links that can be fixed by confirmation.
    pub fn repairable(&self) -> usize {
        self.changes().count()
    }

    fn changes(&self) -> impl Iterator<Item = (&AttachmentReview, &Path)> {
        self.rows
            .iter()
            .filter_map(|(row, _, candidate)| match candidate {
                AttachmentMatch::Unique(path) => Some((row, path.as_path())),
                _ => None,
            })
    }
}

// Walk from the filesystem root so an ancestor link or junction cannot turn
// an apparently local directory choice into a traversal elsewhere.
fn local_tree(path: &Path) -> Result<()> {
    local_path(path)?;
    if !path.is_absolute() || path.components().any(|c| c == Component::ParentDir) {
        return Err(Invalid);
    }
    for part in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        if !local_entry(part)?.is_some_and(|meta| meta.is_dir()) {
            return Err(Invalid);
        }
    }
    Ok(())
}

fn health(row: &AttachmentReview) -> AttachmentHealth {
    let file = &row.file;
    let Some(expected) = &file.sha256 else {
        return AttachmentHealth::Unresolved;
    };
    if file.missing || !file.path.parent().is_some_and(|p| local_tree(p).is_ok()) {
        return AttachmentHealth::Unavailable;
    }
    match digest(&file.path) {
        Ok(hash) if hash == *expected => AttachmentHealth::Verified,
        Ok(_) => AttachmentHealth::Changed,
        Err(_) => AttachmentHealth::Unavailable,
    }
}

fn wanted(row: &AttachmentReview) -> Option<&str> {
    let file = &row.file;
    if row.in_trash || file.mode != AttachmentMode::External || !file.missing {
        return None;
    }
    // A link, directory or permission error is not a moved file.
    if !matches!(local_entry(&file.path), Ok(None)) {
        return None;
    }
    file.sha256.as_deref()
}

fn candidates(
    db: &Connection,
    root: &Path,
    rows: &[Row],
) -> Result<HashMap<String, AttachmentMatch>> {
    local_tree(root)?;
    let mut matches = rows
        .iter()
        .filter_map(|(r, _, _)| wanted(r))
        .map(|sha| (sha.to_owned(), AttachmentMatch::Absent))
        .collect::<HashMap<_, _>>();
    // Never suggest an app-owned copy that could disappear during cleanup.
    let mut excluded = Vec::new();
    for dir in [managed_dir(db)?, staging_dir(db)?] {
        if local_entry(&dir)?.is_some() {
            excluded.push(dir.canonicalize()?);
        }
    }
    let resolved = root.canonicalize()?;
    if excluded.iter().any(|dir| resolved.starts_with(dir)) {
        return Err(Invalid);
    }
    if matches.is_empty() {
        return Ok(matches);
    }
    let mut folders = vec![root.to_owned()];
    while let Some(dir) = folders.pop() {
        local_tree(&dir)?;
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let meta = entry.metadata()?;
            if is_link(&meta) {
                continue;
            }
            let path = entry.path();
            if meta.is_dir() {
                if !excluded.contains(&path.canonicalize()?) {
                    folders.push(path);
                }
            } else if meta.is_file()
                && path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
                && let Ok(sha) = checked_pdf(&path)
                && let Some(found) = matches.get_mut(&sha)
            {
                local_path(&path)?;
                *found = if *found == AttachmentMatch::Absent {
                    AttachmentMatch::Unique(path)
                } else {
                    AttachmentMatch::Ambiguous
                };
            }
        }
    }
    Ok(matches)
}

impl SqliteStore {
    /// Check all PDFs including trash. An optional local folder enables a
    /// recursive search for missing active external PDFs, without writing.
    pub fn audit_attachments(path: &Path, root: Option<&Path>) -> Result<AttachmentAudit> {
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.pragma_update(None, "trusted_schema", false)?;
        let store = Self { db };
        // Release SQLite's read statement before hashing any file.
        let mut rows = store
            .review(true)?
            .into_iter()
            .map(|review| {
                let status = health(&review);
                (review, status, AttachmentMatch::NotSearched)
            })
            .collect::<Vec<_>>();
        if let Some(root) = root {
            let matches = candidates(&store.db, root, &rows)?;
            for (row, _, found) in &mut rows {
                if let Some(proposal) = wanted(row).and_then(|sha| matches.get(sha)) {
                    *found = proposal.clone();
                }
            }
        }
        Ok(AttachmentAudit {
            database: library_path(&store.db)?.to_owned(),
            root: root.map(Path::to_owned),
            rows,
            checked_at: time::OffsetDateTime::now_utc().unix_timestamp(),
        })
    }

    /// Commit all and only the unique matches in the confirmed preview.
    /// Refuse a stale database, source, candidate or newly ambiguous result.
    pub fn repair_external_links(&mut self, audit: &AttachmentAudit) -> Result<usize> {
        if audit.database != library_path(&self.db)? || audit.repairable() == 0 {
            return Err(Invalid);
        }
        let root = audit.root.as_deref().ok_or(Invalid)?;
        // Keep the full directory rescan outside the writer transaction.
        let matches = candidates(&self.db, root, &audit.rows)?;
        let tx = crate::writers::foreground(&mut self.db)?;
        check_schema(&tx, false)?;
        let mut count = 0;
        for (row, path) in audit.changes() {
            let expected = &row.file;
            require_active(&tx, expected.work_id)?;
            if load(&tx, expected.id)? != *expected
                || !matches!(wanted(row).and_then(|sha| matches.get(sha)),
                   Some(AttachmentMatch::Unique(p)) if p == path)
            {
                return Err(Invalid);
            }
            local_tree(path.parent().ok_or(Invalid)?)?;
            // A candidate can change while waiting for the writer or while
            // committing earlier links, even when the path is unchanged.
            if checked_pdf(path)? != expected.sha256.as_deref().ok_or(Invalid)?
                || tx.execute(
                    "UPDATE attachments SET path=?1 WHERE id=?2 AND mode='external'",
                    params![text(path)?, expected.id],
                )? != 1
            {
                return Err(Invalid);
            }
            count += 1;
        }
        tx.commit()?;
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use crate::{AttachmentMode, AttachmentRole, SqliteStore};
    use reference_domain::ReferenceId;
    use rusqlite::functions::FunctionFlags;
    use std::fs;

    #[test]
    fn candidate_replaced_during_batch_rolls_back_every_relink()
    -> Result<(), Box<dyn std::error::Error>> {
        let tmp = tempfile::tempdir()?;
        let db = tmp.path().join("library.sqlite3");
        let mut store = SqliteStore::open(&db)?;
        store.db.execute(
            "INSERT INTO works(citation_key, kind, title) VALUES('fixture', 'article', 'Paper')",
            [],
        )?;
        let original = tmp.path().join("original.pdf");
        let candidate = tmp.path().join("moved.pdf");
        let work = ReferenceId(1);
        fs::write(&original, b"%PDF-1.7 reviewed")?;
        for role in [AttachmentRole::Main, AttachmentRole::Supplement] {
            store.attach(work, &original, role, AttachmentMode::External)?;
        }
        fs::rename(&original, &candidate)?;
        let audit = SqliteStore::audit_attachments(&db, Some(tmp.path()))?;
        assert_eq!(audit.repairable(), 2);

        // Deterministically replace the candidate after scanning and before
        // the second UPDATE. Filesystem changes outlive a SQLite rollback.
        let path = candidate.clone();
        store
            .db
            .create_scalar_function("swap_pdf", 0, FunctionFlags::SQLITE_UTF8, move |_| {
                fs::write(&path, b"%PDF-1.7 replaced")
                    .map_err(|error| rusqlite::Error::UserFunctionError(Box::new(error)))?;
                Ok(1)
            })?;
        store.db.execute_batch(
            "CREATE TEMP TRIGGER changed AFTER UPDATE OF path ON attachments
             WHEN NEW.id=1 BEGIN SELECT swap_pdf(); END;",
        )?;
        assert!(store.repair_external_links(&audit).is_err());
        assert_eq!(fs::read(candidate)?, b"%PDF-1.7 replaced");
        let files = store.attachments(work)?;
        assert_eq!(files.len(), 2);
        assert!(
            files
                .iter()
                .all(|file| file.path == original && file.missing)
        );
        Ok(())
    }
}
