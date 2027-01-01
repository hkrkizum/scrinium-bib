//! Portable backups with explicit PDF coverage and recovery policy.

use std::path::{Path, PathBuf};

use reference_domain::backup::{Coverage, CoverageKind};
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};

use crate::{Result, SqliteStore, StorageError::Snapshot};

use crate::attachments::{digest, library_path, local_entry, relative_source};
use crate::backup::{
    BackupReport, BackupReview, BackupStats, DATABASE, MANIFEST, RestoreOptions,
    catalog::{self, Catalog, Pdf, Source},
    copy_checked, copy_database, copy_settings, fingerprint, hash, publish, require_file,
    stage_in_parent,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::Write,
};

const README: &str = "README.html";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Archive {
    version: u32,
    pub stats: BackupStats,
    pub files: BTreeMap<String, String>,
    pub attachments: Vec<Pdf>,
}

#[derive(Clone, Copy, PartialEq)]
enum Operation<'a> {
    Estimate,
    Check,
    Automatic,
    Full(Option<&'a BackupReview>),
}

fn available(
    database: &Path,
    external: bool,
    original: Option<&str>,
    expected: Option<&str>,
) -> Result<Option<(PathBuf, u64)>> {
    let Some(path) = catalog::original_file(database, external, original)? else {
        return Ok(None);
    };
    let Some(meta) = local_entry(&path)? else {
        return Ok(None);
    };
    if !meta.is_file() {
        return Ok(None);
    }
    if let Some(expected) = expected
        && digest(&path)? != expected
    {
        return Ok(None);
    }
    Ok(Some((path, meta.len())))
}

impl BackupStats {
    pub(super) fn set_coverage(&mut self, coverage: Coverage, kind: CoverageKind) {
        self.partial = coverage.partial(kind, self.partial);
        self.managed = coverage.managed;
        self.external = coverage.external;
        self.bytes = coverage.bytes;
        self.missing = coverage.missing;
        self.pdf_hashes = coverage.pdf_hashes;
        self.pdf_sizes = coverage.pdf_sizes;
    }
}

impl Archive {
    fn create(
        database: &Path,
        staged: &Path,
        op: Operation<'_>,
        progress: impl Fn(u64, u64),
    ) -> Result<Self> {
        let image = staged.join(DATABASE);
        copy_database(database, &image)?;
        let full = matches!(op, Operation::Full(_));
        let catalog = Catalog::read(&image, full)?;
        let mut files = BTreeMap::from([(DATABASE.into(), digest(&image)?)]);
        copy_settings(database, staged, &mut files)?;
        let mut stats = BackupStats {
            works: catalog.works.len() as u64,
            trashed: catalog.trashed(),
            database_bytes: fs::metadata(&image)?.len(),
            automatic: op == Operation::Automatic,
            created: time::OffsetDateTime::now_utc().unix_timestamp(),
            library_id: super::retention::for_image(database, &image)?,
            fingerprint: fingerprint(&files)?,
            ..Default::default()
        };
        let Catalog { works, mut pdfs } = catalog;
        let total = pdfs.len() as u64;
        let partial_allowed =
            matches!(op, Operation::Full(Some(review)) if !review.permitted(false));
        let mut coverage = Coverage::default();
        let kind = match op {
            Operation::Automatic => CoverageKind::Automatic,
            Operation::Estimate => CoverageKind::Estimate,
            Operation::Check | Operation::Full(_) => CoverageKind::Manual,
        };
        for (i, pdf) in pdfs.iter_mut().enumerate() {
            // An inaccessible source counts as missing. A complete snapshot
            // still checks every copied byte against the recorded digest.
            let expected = pdf
                .sha256
                .as_deref()
                .filter(|_| op == Operation::Check || partial_allowed);
            let candidate = available(database, pdf.external, pdf.original.as_deref(), expected)
                .unwrap_or(None);
            if let Some((source, size)) = candidate {
                if full {
                    let dest = staged.join(&pdf.relative);
                    let parent = dest.parent().ok_or(Snapshot)?;
                    fs::create_dir_all(parent)?;
                    let sha = pdf.sha256.as_deref().ok_or(Snapshot)?;
                    copy_checked(&source, &dest, sha)?;
                    files.insert(pdf.relative.clone(), sha.to_owned());
                }
                pdf.bytes = Some(size);
            } else if full && !partial_allowed {
                return Err(Snapshot);
            }
            coverage
                .record(kind, pdf.external, pdf.bytes, pdf.sha256.as_deref())
                .ok_or(Snapshot)?;
            progress(i as u64 + 1, total);
        }
        stats.set_coverage(coverage, kind);
        let mut archive = Self {
            version: 2,
            stats,
            files,
            attachments: pdfs,
        };
        if full || op == Operation::Automatic {
            let html = catalog::readme(&archive.stats, &archive.attachments, &works)?;
            let mut readme = File::create_new(staged.join(README))?;
            readme.write_all(html.as_bytes())?;
            readme.sync_all()?;
            archive.files.insert(README.into(), hash(html.as_bytes()));
            let file = File::create_new(staged.join(MANIFEST))?;
            serde_json::to_writer_pretty(&file, &archive).map_err(|_| Snapshot)?;
            file.sync_all()?;
        }
        Ok(archive)
    }

    pub fn report(&self, target: &Path) -> BackupReport {
        let s = &self.stats;
        BackupReport {
            database: target.join(DATABASE),
            works: s.works,
            managed: s.managed,
            external: s.external,
            missing: s.missing,
        }
    }
}

// The manifest is not a source of path names. Reconstruct names from the
// verified database and reject any extra entries, including nested links.
fn check_layout(source: &Path, valid: &BTreeMap<String, String>) -> Result<()> {
    let mut expected = BTreeSet::from([PathBuf::from(MANIFEST)]);
    let mut directories = BTreeSet::from([PathBuf::new()]);
    for name in valid.keys() {
        let path = Path::new(name);
        expected.insert(path.to_owned());
        for parent in path.ancestors().skip(1) {
            directories.insert(parent.to_owned());
        }
    }
    for dir in &directories {
        let root = source.join(dir);
        if !local_entry(&root)?.is_some_and(|m| m.is_dir()) {
            return Err(Snapshot);
        }
        for entry in fs::read_dir(root)? {
            let entry = entry?;
            let path = dir.join(entry.file_name());
            let meta = local_entry(&entry.path())?.ok_or(Snapshot)?;
            if !(meta.is_file() && expected.remove(&path)
                || meta.is_dir() && directories.contains(&path))
            {
                return Err(Snapshot);
            }
        }
    }
    if !expected.is_empty() {
        return Err(Snapshot);
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(untagged)]
pub(super) enum Header {
    Current(Box<Archive>),
    Legacy(super::Manifest),
}

pub(super) fn header(source: &Path) -> Result<Header> {
    super::real_directory(source)?;
    let file = source.join(MANIFEST);
    require_file(&file)?;
    let header: Header = serde_json::from_reader(File::open(file)?).map_err(|_| Snapshot)?;
    match &header {
        Header::Legacy(m) if m.version == 1 => Ok(header),
        Header::Current(a) if a.version == 2 => Ok(header),
        _ => Err(Snapshot),
    }
}

impl Archive {
    // Work on a private image to avoid creating SQLite sidecars in the archive
    // or opening unverified sidecars supplied with an untrusted database.
    pub fn verify(&self, source: &Path, staged: &Path) -> Result<()> {
        let image = staged.join(DATABASE);
        let hash = self.files.get(DATABASE).ok_or(Snapshot)?;
        copy_checked(&source.join(DATABASE), &image, hash)?;
        let catalog = Catalog::read(&image, false)?;
        let mut files = BTreeMap::from([(DATABASE.into(), hash.clone())]);
        copy_settings(&source.join(DATABASE), staged, &mut files)?;
        let mut stats = BackupStats {
            works: catalog.works.len() as u64,
            trashed: catalog.trashed(),
            database_bytes: fs::metadata(&image)?.len(),
            automatic: self.stats.automatic,
            fingerprint: fingerprint(&files)?,
            created: self.stats.created,
            library_id: self.stats.library_id.clone(),
            ..Default::default()
        };
        if catalog.pdfs.len() != self.attachments.len() {
            return Err(Snapshot);
        }
        let mut coverage = Coverage::default();
        let kind = if self.stats.automatic {
            CoverageKind::Automatic
        } else {
            CoverageKind::Manual
        };
        for (mut expected, pdf) in catalog.pdfs.into_iter().zip(&self.attachments) {
            expected.bytes = pdf.bytes;
            if &expected != pdf || pdf.bytes.is_some() && pdf.sha256.is_none() {
                return Err(Snapshot);
            }
            if !stats.automatic
                && let Some(size) = pdf.bytes
            {
                let (_, path) = relative_source(source, Path::new(&expected.relative))?;
                require_file(&path)?;
                let sha = digest(&path)?;
                if size != fs::metadata(&path)?.len() || Some(&sha) != pdf.sha256.as_ref() {
                    return Err(Snapshot);
                }
                files.insert(expected.relative, sha);
            }
            coverage
                .record(kind, pdf.external, pdf.bytes, pdf.sha256.as_deref())
                .ok_or(Snapshot)?;
        }
        stats.set_coverage(coverage, kind);
        let readme = source.join(README);
        require_file(&readme)?;
        files.insert(README.into(), digest(&readme)?);
        if stats != self.stats || files != self.files {
            return Err(Snapshot);
        }
        check_layout(source, &files)
    }
}

impl SqliteStore {
    fn inspect_live(&self, op: Operation<'_>) -> Result<BackupStats> {
        let tmp = tempfile::tempdir()?;
        Ok(Archive::create(library_path(&self.db)?, tmp.path(), op, |_, _| {})?.stats)
    }

    /// Estimate space and coverage using file metadata, without reading PDFs.
    pub fn backup_preflight(&self) -> Result<BackupStats> {
        self.inspect_live(Operation::Estimate)
    }

    /// Estimate reminder coverage without creating an image or reading settings
    /// and PDF contents. Image size, fingerprint, identity and creation time
    /// are unset. Never use this estimate to approve or prune a backup.
    pub fn backup_reminder(path: &Path) -> Result<BackupStats> {
        let (database, mut stats, sources) = {
            let mut db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
            db.pragma_update(None, "trusted_schema", false)?;
            let database = library_path(&db)?.to_owned();
            let tx = db.transaction()?;
            crate::migration::check_preview(&tx)?;
            let stats = BackupStats {
                works: tx.query_row("SELECT count(*) FROM works", [], |r| r.get::<_, i64>(0))?
                    as u64,
                trashed: tx.query_row("SELECT count(*) FROM trash", [], |r| r.get::<_, i64>(0))?
                    as u64,
                ..Default::default()
            };
            let digest = crate::attachments::missing::digest_column(&tx)?;
            let mut query = tx.prepare(&format!(
                "SELECT mode,path,{digest} FROM attachments a ORDER BY work_id,id"
            ))?;
            let mut rows = query.query([])?;
            let mut sources = Vec::new();
            while let Some(row) = rows.next()? {
                sources.push(Source::read(row, 0)?);
            }
            (database, stats, sources)
        };
        // Drop the reader before checking potentially slow or offline paths.
        let mut coverage = Coverage::default();
        for source in sources {
            // Match preflight: inaccessible files count as missing.
            let size = available(&database, source.external, source.original.as_deref(), None)
                .unwrap_or(None)
                .map(|(_, bytes)| bytes);
            coverage
                .record(
                    CoverageKind::Estimate,
                    source.external,
                    size,
                    source.sha256.as_deref(),
                )
                .ok_or(Snapshot)?;
        }
        stats.set_coverage(coverage, CoverageKind::Estimate);
        Ok(stats)
    }

    /// Verify current PDF hashes before requesting partial backup consent.
    pub fn full_backup_preflight(&self) -> Result<BackupStats> {
        self.inspect_live(Operation::Check)
    }

    /// Verify PDF contents and capture the exact set to show for confirmation.
    pub fn review_backup(&self) -> Result<BackupReview> {
        let tmp = tempfile::tempdir()?;
        let archive = Archive::create(
            library_path(&self.db)?,
            tmp.path(),
            Operation::Check,
            |_, _| {},
        )?;
        Ok(BackupReview::backup(&archive.stats, &archive.attachments))
    }

    fn snapshot(
        &self,
        target: &Path,
        op: Operation<'_>,
        progress: impl Fn(u64, u64),
    ) -> Result<BackupReport> {
        let target = std::path::absolute(target)?;
        let staged = stage_in_parent(&target)?;
        let archive = Archive::create(library_path(&self.db)?, staged.path(), op, progress)?;
        if let Operation::Full(Some(review)) = op {
            review.confirm(&BackupReview::backup(&archive.stats, &archive.attachments))?;
        }
        publish(staged, &target)?;
        Ok(archive.report(&target))
    }

    /// Save a portable SQLite image and per-library preferences without PDFs.
    pub fn automatic_backup(&self, target: impl AsRef<Path>) -> Result<BackupReport> {
        self.snapshot(target.as_ref(), Operation::Automatic, |_, _| {})
    }

    /// For non-interactive backups, bind any omissions to a check at call time.
    /// Interactive clients should pass the user's review to `full_backup_reviewed`.
    pub fn full_backup(
        &self,
        target: impl AsRef<Path>,
        allow_partial: bool,
        progress: impl Fn(u64, u64),
    ) -> Result<BackupReport> {
        let review = allow_partial.then(|| self.review_backup()).transpose()?;
        self.snapshot(target.as_ref(), Operation::Full(review.as_ref()), progress)
    }

    /// Publish only if the staged backup matches the confirmed preflight.
    pub fn full_backup_reviewed(
        &self,
        target: impl AsRef<Path>,
        review: &BackupReview,
        progress: impl Fn(u64, u64),
    ) -> Result<BackupReport> {
        self.snapshot(target.as_ref(), Operation::Full(Some(review)), progress)
    }

    /// Read manifest statistics without verifying file contents.
    pub fn backup_info(source: &Path) -> Result<BackupStats> {
        match header(source)? {
            Header::Current(a) => Ok(a.stats),
            Header::Legacy(m) => Ok(BackupStats {
                works: m.works,
                managed: m.managed,
                external: m.external,
                missing: m.unresolved,
                ..Default::default()
            }),
        }
    }

    /// Check the complete, closed set of files before relying on a snapshot.
    pub fn verify_backup(source: &Path) -> Result<BackupStats> {
        let tmp = tempfile::tempdir()?;
        match header(source)? {
            Header::Current(a) => {
                a.verify(source, tmp.path())?;
                Ok(a.stats)
            }
            Header::Legacy(m) => {
                Ok(
                    Self::stage_legacy(source, tmp.path(), &m, &RestoreOptions::default())?
                        .stats()
                        .clone(),
                )
            }
        }
    }
}

impl SqliteStore {
    /// Seal the manifest of a verified, automatic generation before adding it
    /// to the durable cleanup queue. Never authorize a manual or foreign copy.
    pub fn prepare_automatic_cleanup(
        path: &Path,
        library: &str,
        created: i64,
        fingerprint: &str,
    ) -> Result<String> {
        super::real_directory(path)?;
        let manifest = path.join(MANIFEST);
        require_file(&manifest)?;
        let seal = digest(&manifest)?;
        let stats = Self::verify_backup(path)?;
        if stats.library_id != library
            || !stats.automatic
            || stats.partial
            || stats.created != created
            || stats.fingerprint != fingerprint
            || digest(&manifest)? != seal
        {
            return Err(Snapshot);
        }
        Ok(seal)
    }

    /// Resume a previously approved cleanup, even after partial removal.
    /// The caller must hold the library's receipt lock. Never follow a link
    /// or a filename from the archive. Keep the sealed manifest until last.
    pub fn resume_automatic_cleanup(
        root: &Path,
        path: &Path,
        library: &str,
        seal: &str,
    ) -> Result<()> {
        Self::check_backup_parent(root)?;
        if root.file_name().and_then(|n| n.to_str()) != Some(&format!("Scrinium-{library}"))
            || path.parent() != Some(root)
            || !path
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| n.strip_prefix("auto-"))
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))
        {
            return Err(Snapshot);
        }
        if local_entry(path)?.is_none() {
            return Ok(());
        }
        super::real_directory(path)?;
        if fs::read_dir(path)?.next().is_none() {
            return Ok(fs::remove_dir(path)?);
        }
        let manifest = path.join(MANIFEST);
        let Header::Current(archive) = header(path)? else {
            return Err(Snapshot);
        };
        if !archive.stats.automatic
            || archive.stats.partial
            || archive.stats.library_id != library
            || digest(&manifest)? != seal
        {
            return Err(Snapshot);
        }
        let mut remaining = Vec::new();
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            let name = entry.file_name();
            let name = name.to_str().ok_or(Snapshot)?;
            if name == MANIFEST {
                continue;
            }
            if !matches!(
                name,
                DATABASE
                    | README
                    | "library.toml"
                    | "library.sqlite3.editor-settings"
                    | "library.sqlite3.list-settings"
            ) {
                return Err(Snapshot);
            }
            require_file(&entry.path())?;
            if archive.files.get(name) != Some(&digest(&entry.path())?) {
                return Err(Snapshot);
            }
            remaining.push(entry.path());
        }
        for file in remaining {
            fs::remove_file(file)?;
        }
        fs::remove_file(manifest)?;
        Ok(fs::remove_dir(path)?)
    }
}
