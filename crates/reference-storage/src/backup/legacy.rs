//! Compatibility with the original manifest and its external PDF links.
use super::{
    BackupReport, BackupReview, BackupStats, DATABASE, MANIFEST, Manifest, MissingPdf,
    RestoreOptions, checked_pdf, copy_checked, copy_database, copy_settings, fingerprint, publish,
    real_directory, sibling, stage_in_parent,
};
use crate::attachments::{digest, library_path, local_entry, local_path, managed_path};
use crate::{Result, SqliteStore, StorageError::Snapshot};
use rusqlite::{Connection, OpenFlags};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    path::Path,
};

// Keep derived review data out of the version-one manifest.
struct LegacyContents {
    manifest: Manifest,
    missing: Vec<MissingPdf>,
    trashed: u64,
    bytes: u64,
}

fn copy_contents(
    source_db: &Path,
    staged: &Path,
    expected: Option<&Manifest>,
) -> Result<LegacyContents> {
    let staged_db = staged.join(DATABASE);
    let hash = digest(&staged_db)?;
    if let Some(manifest) = expected
        && manifest.files.get(DATABASE) != Some(&hash)
    {
        return Err(Snapshot);
    }
    let mut db = Connection::open_with_flags(&staged_db, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.pragma_update(None, "trusted_schema", false)?;
    let tx = db.transaction()?;
    crate::migration::verify_snapshot(&tx)?;
    let trashed =
        tx.query_row("SELECT count(*) FROM trash", [], |row| row.get::<_, i64>(0))? as u64;
    let mut bytes = 0u64;
    let mut manifest = Manifest {
        version: 1,
        works: tx.query_row("SELECT count(*) FROM works", [], |row| row.get::<_, i64>(0))? as u64,
        external: 0,
        managed: 0,
        unresolved: 0,
        files: BTreeMap::from([(DATABASE.to_owned(), hash)]),
    };
    let source_files = sibling(source_db, ".files");
    let target_files = sibling(&staged_db, ".files");
    fs::create_dir(&target_files)?;
    let mut missing = Vec::new();
    let digest = crate::attachments::missing::digest_column(&tx)?;
    let mut query = tx.prepare(&format!(
        "SELECT mode,path,{digest},id,work_id,name FROM attachments a ORDER BY work_id,id"
    ))?;
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
        let path: Option<String> = row.get(1)?;
        let hash: Option<String> = row.get(2)?;
        match (row.get::<_, String>(0)?.as_str(), path, hash.as_ref()) {
            ("managed", Some(name), Some(hash)) => {
                let file = managed_path(&source_files, &name)?;
                let copied = copy_checked(&file, &target_files.join(&name), hash)?;
                bytes = bytes.checked_add(copied).ok_or(Snapshot)?;
                manifest
                    .files
                    .insert(format!("{DATABASE}.files/{name}"), hash.clone());
                manifest.managed += 1;
                continue;
            }
            ("managed", None, _) => manifest.unresolved += 1,
            ("external", Some(name), Some(expected_hash)) => {
                let file = Path::new(&name);
                local_path(file)?;
                if !file.is_absolute() {
                    return Err(Snapshot);
                }
                manifest.external += 1;
                if matches!(local_entry(file), Ok(Some(meta)) if meta.is_file()) {
                    // Legacy backups retain absolute external links. Missing
                    // targets are reviewable, but a reused path must never
                    // silently attach an unrelated document on restoration.
                    if expected.is_some() {
                        real_directory(file.parent().ok_or(Snapshot)?)?;
                        if !checked_pdf(file, expected_hash)? {
                            return Err(Snapshot);
                        }
                    }
                    continue;
                }
            }
            _ => return Err(Snapshot),
        }
        missing.push(MissingPdf {
            id: row.get(3)?,
            work_id: row.get(4)?,
            name: row.get(5)?,
            sha256: hash,
        });
    }
    copy_settings(source_db, staged, &mut manifest.files)?;
    #[cfg(unix)]
    File::open(target_files)?.sync_all()?;
    Ok(LegacyContents {
        manifest,
        missing,
        trashed,
        bytes,
    })
}

fn report(folder: &Path, manifest: &Manifest, missing: u64) -> BackupReport {
    BackupReport {
        database: folder.join(DATABASE),
        works: manifest.works,
        managed: manifest.managed,
        external: manifest.external,
        missing,
    }
}

impl SqliteStore {
    /// Take a consistent snapshot into a new or empty directory. External
    /// files stay in place. A missing or modified managed file fails closed.
    pub fn backup_to(&mut self, target: impl AsRef<Path>) -> Result<BackupReport> {
        let target = std::path::absolute(target)?;
        let staged = stage_in_parent(&target)?;
        let source = library_path(&self.db)?;
        copy_database(source, &staged.path().join(DATABASE))?;
        let LegacyContents {
            manifest, missing, ..
        } = copy_contents(source, staged.path(), None)?;
        let file = File::create_new(staged.path().join(MANIFEST))?;
        serde_json::to_writer_pretty(&file, &manifest).map_err(|_| Snapshot)?;
        file.sync_all()?;
        drop(file);
        publish(staged, &target)?;
        Ok(report(&target, &manifest, missing.len() as u64))
    }

    pub(super) fn stage_legacy(
        source: &Path,
        staged: &Path,
        expected: &Manifest,
        options: &RestoreOptions,
    ) -> Result<BackupReview> {
        let db = source.join(DATABASE);
        let database_bytes = copy_checked(
            &db,
            &staged.join(DATABASE),
            expected.files.get(DATABASE).ok_or(Snapshot)?,
        )?;
        let LegacyContents {
            manifest: actual,
            missing,
            trashed,
            bytes,
        } = copy_contents(&db, staged, Some(expected))?;
        if expected != &actual {
            return Err(Snapshot);
        }
        let stats = BackupStats {
            works: actual.works,
            trashed,
            bytes,
            managed: actual.managed,
            external: actual.external,
            missing: missing.len() as u64,
            fingerprint: fingerprint(&actual.files)?,
            database_bytes,
            ..Default::default()
        };
        BackupReview::restore(source, options, stats, missing, Vec::new())
    }
}
