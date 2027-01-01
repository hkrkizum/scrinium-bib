//! Keep PDF verification and copy outside SQLite transactions. The marker
//! covers power loss; the file lock distinguishes an active writer from a
//! crash when another process opens the library during the copy.
use super::paths::{ensure_dir, file_name, local_entry, managed_dir, staging_dir};
use crate::{Result, StorageError::Attachment as Invalid};
use rusqlite::Transaction;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, TryLockError},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
use tempfile::{Builder, NamedTempFile, TempDir};

pub(super) static UNINTERRUPTED: AtomicBool = AtomicBool::new(false);

pub(super) fn checkpoint(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        // The import row is durable already. Unpublished files are counted
        // as missing so a replay can recover them without a duplicate work.
        return Err(Invalid);
    }
    Ok(())
}

fn chunks(
    source: &Path,
    cancel: &AtomicBool,
    mut process: impl FnMut(&[u8]) -> Result<()>,
) -> Result<()> {
    let mut input = File::open(source)?;
    let mut buf = [0; 64 * 1024];
    loop {
        checkpoint(cancel)?;
        let n = input.read(&mut buf)?;
        if n == 0 {
            return Ok(());
        }
        process(&buf[..n])?;
    }
}

pub(crate) fn digest(path: &Path) -> Result<String> {
    digest_while(path, &UNINTERRUPTED)
}

pub(crate) fn checked_pdf(path: &Path) -> Result<String> {
    checked_pdf_while(path, &UNINTERRUPTED)
}

pub(crate) fn checked_pdf_while(path: &Path, cancel: &AtomicBool) -> Result<String> {
    if !local_entry(path)?.is_some_and(|meta| meta.is_file()) {
        return Err(Invalid);
    }
    let mut header = [0; 5];
    File::open(path)?.read_exact(&mut header)?;
    if &header != b"%PDF-" {
        return Err(Invalid);
    }
    digest_while(path, cancel)
}

#[cfg(test)]
thread_local! {
    pub(in crate::attachments) static HASHES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn digest_while(path: &Path, cancel: &AtomicBool) -> Result<String> {
    let mut sha = Sha256::new();
    chunks(path, cancel, |bytes| {
        sha.update(bytes);
        Ok(())
    })?;
    #[cfg(test)]
    HASHES.set(HASHES.get() + 1);
    Ok(sha.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

const LEASE: &str = "active";

pub(super) fn in_use(marker: &Path) -> Result<bool> {
    let lease = marker.join(LEASE);
    let Some(meta) = local_entry(&lease)? else {
        // Earlier versions used only a marker. Their entire copy operation
        // holds the SQLite writer, so they cannot be active during recovery.
        return Ok(false);
    };
    if !meta.is_file() {
        return Err(Invalid);
    }
    let file = match File::options().read(true).write(true).open(lease) {
        Ok(file) => file,
        // Concurrent completion can remove a directory during enumeration.
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.into()),
    };
    match file.try_lock() {
        Ok(()) => Ok(false),
        Err(TryLockError::WouldBlock) => Ok(true),
        Err(TryLockError::Error(e)) => Err(e.into()),
    }
}

pub(super) struct Staged {
    file: NamedTempFile,
    marker: TempDir,
    // Keep the lock until the staged file and its marker are dropped.
    _lease: File,
    target: PathBuf,
}

impl Staged {
    // Only creation of the marker and acquisition of its lease require the
    // writer. Never leave a gap where recovery could see an unlocked marker.
    pub(super) fn reserve(tx: &Transaction<'_>) -> Result<Self> {
        let root = managed_dir(tx)?;
        let pending = staging_dir(tx)?;
        ensure_dir(&root)?;
        ensure_dir(&pending)?;
        let marker = Builder::new()
            .prefix("pdf-")
            .rand_bytes(24)
            .tempdir_in(pending)?;
        let lease = File::create_new(marker.path().join(LEASE))?;
        lease.try_lock().map_err(io::Error::from)?;
        let file = NamedTempFile::new_in(marker.path())?;
        let target = root.join(format!("{}.pdf", file_name(marker.path())?));
        Ok(Self {
            file,
            marker,
            _lease: lease,
            target,
        })
    }

    pub(super) fn copy(
        &mut self,
        source: &Path,
        expected: &str,
        cancel: &AtomicBool,
    ) -> Result<String> {
        chunks(source, cancel, |bytes| {
            self.file.write_all(bytes)?;
            #[cfg(test)]
            copy_hook::pause()?;
            Ok(())
        })?;
        self.file.flush()?;
        self.file.as_file().sync_all()?;
        if digest_while(self.file.path(), cancel)? != expected {
            return Err(crate::StorageError::AttachmentHashMismatch);
        }
        Ok(file_name(&self.target)?.to_owned())
    }

    pub(super) fn publish(self, tx: Transaction<'_>) -> Result<()> {
        local_entry(self.marker.path())?;
        local_entry(self.target.parent().ok_or(Invalid)?)?;
        self.file
            .persist_noclobber(&self.target)
            .map_err(|error| error.error)?;
        let finish = || -> Result<()> {
            #[cfg(unix)]
            File::open(self.target.parent().ok_or(Invalid)?)?.sync_all()?;
            tx.commit()?;
            Ok(())
        };
        if let Err(error) = finish() {
            if fs::remove_file(&self.target).is_err() {
                // Retain the marker for the next open if unlink must wait.
                let _ = self.marker.keep();
            }
            return Err(error);
        }
        Ok(())
    }
}

#[cfg(test)]
pub(super) mod copy_hook {
    use super::Result;
    use std::cell::RefCell;

    type Hook = Box<dyn FnOnce() -> Result<()>>;

    thread_local! {
        static PAUSE: RefCell<Option<Hook>> = const { RefCell::new(None) };
    }

    pub(in crate::attachments) fn on_copy(f: impl FnOnce() -> Result<()> + 'static) {
        PAUSE.set(Some(Box::new(f)));
    }

    pub(super) fn pause() -> Result<()> {
        if let Some(callback) = PAUSE.take() {
            callback()?;
        }
        Ok(())
    }
}
