//! Verify the selected source and recover only objects matching stored digests.
//! No PDF path read from an archive is used to write outside the staging area.
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
};

use reference_domain::attachment::{RecoverySource, recovery_sources};
use rusqlite::{Connection, OpenFlags, config::DbConfig, params};
use sha2::{Digest, Sha256};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

use crate::attachments::{local_path, missing, relative_source};
use crate::backup::{
    BackupReport, BackupReview, BackupStats, DATABASE, MANIFEST, MissingPdf, RestoreOptions,
    catalog::{Catalog, Pdf},
    checked_pdf, copy_checked, publish, require_file, sibling,
    snapshot::{Archive, Header, header},
    stage_in_parent,
};
use crate::{Result, SqliteStore, StorageError::Snapshot};

// Never execute a trigger supplied by an archive while updating its private copy.
fn staged_writer(database: &Path) -> Result<Connection> {
    let db = Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    db.pragma_update(None, "trusted_schema", false)?;
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER, false)?;
    Ok(db)
}

// Only an explicitly selected live library can authorize original paths.
// Relinking from a full archive is also opt-in and requires matching bytes.
struct Sources {
    by_digest: BTreeMap<String, PathBuf>,
    relink: bool,
}

impl Sources {
    fn new(
        source: &Path,
        options: &RestoreOptions,
        archive: &Archive,
        database: &Path,
    ) -> Result<Self> {
        let mut by_digest = BTreeMap::new();
        let mut index_copies = |folder: &Path, verified: &Archive| -> Result<()> {
            for item in &verified.attachments {
                if item.bytes.is_some() {
                    let (_, path) = relative_source(folder, Path::new(&item.relative))?;
                    by_digest.insert(item.sha256.clone().ok_or(Snapshot)?, path);
                }
            }
            Ok(())
        };
        if let Some(folder) = &options.rescue {
            let Header::Current(full) = header(folder)? else {
                return Err(Snapshot);
            };
            if full.stats.automatic || full.stats.partial {
                return Err(Snapshot);
            }
            let scratch = tempfile::tempdir()?;
            full.verify(folder, scratch.path())?;
            index_copies(folder, &full)?;
        }
        // A missing attachment may have a verified twin under a different
        // work or role in the same partial snapshot. Automatic snapshots
        // record sizes but contain no files, so never index their metadata.
        if archive.stats.partial {
            index_copies(source, archive)?;
        }
        if let Some(live) = &options.library
            && (archive.stats.automatic || archive.stats.partial)
        {
            local_path(live)?;
            // A lost database need not imply a lost managed directory.
            // Only validated managed tokens may come from the snapshot.
            for item in &archive.attachments {
                if !item.external
                    && let Some(hash) = &item.sha256
                    && !by_digest.contains_key(hash)
                    && let Ok(Some(path)) = item.original_file(live)
                    && checked_pdf(&path, hash).unwrap_or(false)
                {
                    by_digest.insert(hash.clone(), path);
                }
            }
            // Only trust external paths from a matching live library.
            let scratch = tempfile::tempdir()?;
            let image = scratch.path().join(DATABASE);
            if super::copy_database(live, &image).is_ok()
                && super::retention::rescue_matches(
                    live,
                    &image,
                    database,
                    &archive.stats.library_id,
                )
                .unwrap_or(false)
                && let Ok(current) = Catalog::read(&image, false)
            {
                for item in current.pdfs {
                    if let Some(hash) = &item.sha256
                        && !by_digest.contains_key(hash)
                        && let Ok(Some(path)) = item.original_file(live)
                        && checked_pdf(&path, hash).unwrap_or(false)
                    {
                        by_digest.insert(hash.clone(), path);
                    }
                }
            }
        }
        Ok(Self {
            by_digest,
            relink: options.relink,
        })
    }

    fn resolve(
        &self,
        source: &Path,
        pdf: &Pdf,
        automatic: bool,
    ) -> Result<Option<(PathBuf, bool)>> {
        let Some(hash) = &pdf.sha256 else {
            return Ok(None);
        };
        for candidate in recovery_sources(self.relink, pdf.external, automatic, pdf.bytes.is_some())
        {
            match candidate {
                RecoverySource::Original => {
                    if let Ok(Some(original)) = pdf.original_file(&source.join(DATABASE))
                        && checked_pdf(&original, hash).unwrap_or(false)
                    {
                        return Ok(Some((original, true)));
                    }
                }
                RecoverySource::Archive => {
                    let (_, path) = relative_source(source, Path::new(&pdf.relative))?;
                    return Ok(Some((path, false)));
                }
                RecoverySource::Rescue => {
                    return Ok(self.by_digest.get(hash).cloned().map(|p| (p, false)));
                }
            }
        }
        Ok(None)
    }
}

impl Archive {
    fn recover(
        &self,
        source: &Path,
        staged: &Path,
        options: &RestoreOptions,
        commit: bool,
    ) -> Result<BackupReview> {
        self.verify(source, staged)?;
        let database = staged.join(DATABASE);
        let sources = Sources::new(source, options, self, &database)?;
        let managed = sibling(&database, ".files");
        let mut missing = Vec::new();
        let mut linked = Vec::new();
        let mut stats = BackupStats {
            managed: 0,
            external: 0,
            missing: 0,
            bytes: 0,
            pdf_sizes: Vec::new(),
            pdf_hashes: Vec::new(),
            ..self.stats.clone()
        };
        // All changes are private to the copy. The original archive and any
        // live rescue library remain read-only through the entire operation.
        let mut db = staged_writer(&database)?;
        let tx = db.transaction()?;
        if commit {
            fs::create_dir(&managed)?;
        }
        for pdf in &self.attachments {
            let Some((file, link)) = sources.resolve(source, pdf, self.stats.automatic)? else {
                stats.missing += 1;
                missing.push(MissingPdf::from(pdf));
                if commit {
                    if !options.allow_partial {
                        return Err(Snapshot);
                    }
                    // Do not let a stale absolute link open an unrelated file.
                    tx.execute(
                        "UPDATE attachments SET mode='managed',path=NULL,sha256=NULL,
                         origin=coalesce(origin, 'backup-missing:' || id) WHERE id=?1",
                        [pdf.id],
                    )?;
                    if let Some(hash) = &pdf.sha256 {
                        missing::remember(&tx, pdf.id, hash)?;
                    }
                }
                continue;
            };
            let hash = pdf.sha256.as_deref().ok_or(Snapshot)?;
            let size = fs::metadata(&file)?.len();
            stats.bytes = stats.bytes.checked_add(size).ok_or(Snapshot)?;
            stats.pdf_hashes.push(hash.into());
            stats.pdf_sizes.push(size);
            if link {
                stats.external += 1;
                linked.push((pdf.id, size));
                continue;
            }
            stats.managed += 1;
            if commit {
                // Recovered links and earlier partial restores have no
                // managed token to reuse. Allocate one in this new library.
                let new_path = pdf.external || pdf.original.is_none();
                let name = if new_path {
                    // Unique per attachment, even for repeated identical PDFs.
                    format!("pdf-{:024x}.pdf", pdf.id)
                } else {
                    pdf.original.as_ref().ok_or(Snapshot)?.clone()
                };
                copy_checked(&file, &managed.join(&name), hash)?;
                if new_path {
                    tx.execute(
                        "UPDATE attachments SET mode='managed',path=?1,sha256=?2 WHERE id=?3",
                        params![name, hash, pdf.id],
                    )?;
                    missing::forget(&tx, pdf.id)?;
                }
            }
        }
        if commit {
            crate::lineage::fork(&tx)?;
            crate::migration::verify_snapshot(&tx)?;
            tx.commit()?;
            #[cfg(unix)]
            File::open(&managed)?.sync_all()?;
        }
        BackupReview::restore(source, options, stats, missing, linked)
    }
}

impl SqliteStore {
    /// Verify a snapshot and publish the restored library into a separate
    /// empty folder. Never open the backup itself as a writable database.
    pub fn restore_from(
        source: impl AsRef<Path>,
        target: impl AsRef<Path>,
    ) -> Result<BackupReport> {
        Self::restore_snapshot(source.as_ref(), target.as_ref(), &RestoreOptions::default())
    }

    /// Verify selected resources and estimate unresolved PDFs without publishing.
    pub fn restore_preflight(source: &Path, options: &RestoreOptions) -> Result<BackupStats> {
        Ok(Self::review_restore(source, options)?.stats().clone())
    }

    /// Capture the verified archive, recovery sources and unresolved PDF identities.
    pub fn review_restore(source: &Path, options: &RestoreOptions) -> Result<BackupReview> {
        let scratch = tempfile::tempdir()?;
        match header(source)? {
            Header::Legacy(m) => Self::stage_legacy(source, scratch.path(), &m, options),
            Header::Current(archive) => archive.recover(source, scratch.path(), options, false),
        }
    }

    /// Restore into a separate directory. Version one retains its original
    /// external links, as those backups never contained their bytes.
    pub fn restore_snapshot(
        source: &Path,
        target: &Path,
        options: &RestoreOptions,
    ) -> Result<BackupReport> {
        let review = options
            .allow_partial
            .then(|| Self::review_restore(source, options))
            .transpose()?;
        Self::restore_to(source, target, options, review.as_ref())
    }

    /// Publish a restore only when its staged contents match the user's review.
    pub fn restore_reviewed(
        source: &Path,
        target: &Path,
        options: &RestoreOptions,
        review: &BackupReview,
    ) -> Result<BackupReport> {
        if !options.allow_partial && !review.missing().is_empty() {
            return Err(Snapshot);
        }
        Self::restore_to(source, target, options, Some(review))
    }

    fn restore_to(
        source: &Path,
        target: &Path,
        options: &RestoreOptions,
        review: Option<&BackupReview>,
    ) -> Result<BackupReport> {
        let archive = header(source)?;
        let target = std::path::absolute(target)?;
        let staged = stage_in_parent(&target)?;
        let actual = match archive {
            Header::Legacy(m) => {
                let actual = Self::stage_legacy(source, staged.path(), &m, options)?;
                // A v1 archive may include a modern retention token, including
                // copies created when relocating a library. Fork only after
                // verifying the unmodified image against its manifest.
                let mut db = staged_writer(&staged.path().join(DATABASE))?;
                let tx = db.transaction()?;
                crate::lineage::fork(&tx)?;
                crate::migration::verify_snapshot(&tx)?;
                tx.commit()?;
                actual
            }
            Header::Current(a) => a.recover(source, staged.path(), options, true)?,
        };
        if let Some(review) = review {
            review.confirm(&actual)?;
        }
        let stats = actual.stats();
        publish(staged, &target)?;
        Ok(BackupReport {
            database: target.join(DATABASE),
            works: stats.works,
            managed: stats.managed,
            external: stats.external,
            missing: stats.missing,
        })
    }

    /// Export only verified files with portable relative names, using stored
    /// ZIP64 entries. Restore from a separate, fully extracted directory.
    pub fn export_backup_zip(source: &Path, target: &Path) -> Result<()> {
        let Header::Current(archive) = header(source)? else {
            return Err(Snapshot);
        };
        archive.verify(source, tempfile::tempdir()?.path())?;
        let target = std::path::absolute(target)?;
        local_path(&target)?;
        let parent = target.parent().ok_or(Snapshot)?;
        Self::check_backup_parent(parent)?;
        if parent.canonicalize()?.starts_with(source.canonicalize()?) {
            return Err(Snapshot);
        }
        let tmp = tempfile::NamedTempFile::new_in(parent)?;
        let mut writer = ZipWriter::new(tmp);
        let options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Stored)
            .large_file(true);
        let mut buffer = [0u8; 64 * 1024];
        for (name, expected) in &archive.files {
            let (_, path) = relative_source(source, Path::new(name))?;
            require_file(&path)?;
            writer.start_file(name, options).map_err(|_| Snapshot)?;
            // Files may change between verification and streaming a large ZIP.
            let mut input = File::open(path)?;
            let mut sha = Sha256::new();
            loop {
                let n = input.read(&mut buffer)?;
                if n == 0 {
                    break;
                }
                sha.update(&buffer[..n]);
                writer.write_all(&buffer[..n])?;
            }
            if sha
                .finalize()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
                != *expected
            {
                return Err(Snapshot);
            }
        }
        writer.start_file(MANIFEST, options).map_err(|_| Snapshot)?;
        serde_json::to_writer_pretty(&mut writer, &archive).map_err(|_| Snapshot)?;
        let tmp = writer.finish().map_err(|_| Snapshot)?;
        tmp.as_file().sync_all()?;
        Self::check_backup_parent(parent)?;
        tmp.persist_noclobber(target).map_err(|e| e.error)?;
        Ok(())
    }
}
