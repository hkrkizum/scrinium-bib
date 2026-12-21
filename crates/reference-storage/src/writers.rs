//! Let foreground operations acquire SQLite's single writer between import rows.
//! Only coordinate connections for the same database in this process.
//! SQLite owns all actual locking, including conflicts with other processes.

use rusqlite::{Connection, Transaction, TransactionBehavior};
use std::{
    collections::BTreeMap,
    sync::{Condvar, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

static REQUESTS: Mutex<BTreeMap<String, usize>> = Mutex::new(BTreeMap::new());
static RESERVED: Condvar = Condvar::new();

fn requests() -> MutexGuard<'static, BTreeMap<String, usize>> {
    REQUESTS.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) fn foreground(db: &mut Connection) -> rusqlite::Result<Transaction<'_>> {
    let path = db.path().unwrap_or_default().to_owned();
    *requests().entry(path.clone()).or_default() += 1;
    // Never hold the shared mutex while acquiring a SQLite lock.
    let result = db.transaction_with_behavior(TransactionBehavior::Immediate);
    let mut pending = requests();
    if let Some(count) = pending.get_mut(&path) {
        *count -= 1;
        if *count == 0 {
            pending.remove(&path);
            RESERVED.notify_all();
        }
    }
    result
}

pub(super) fn yield_to_foreground(db: &Connection) {
    // SQLite's busy handler may be sleeping for up to 100 ms when a batch
    // commits. Let it wake up before starting the next row. Bound the wait
    // even if another process is keeping both connections from writing.
    let path = db.path().unwrap_or_default();
    let _turn = RESERVED
        .wait_timeout_while(requests(), Duration::from_millis(150), |pending| {
            pending.contains_key(path)
        })
        .unwrap_or_else(PoisonError::into_inner);
}

#[cfg(test)]
fn waiting(db: &Connection) -> bool {
    requests().contains_key(db.path().unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use crate::SqliteStore;
    use reference_application::TrashStore;
    use rusqlite::Connection;
    use std::time::{Duration, Instant};

    #[test]
    fn foreground_reservations_are_per_library_and_clear_after_success_or_busy()
    -> Result<(), Box<dyn std::error::Error>> {
        let tmp = tempfile::tempdir()?;
        let file = tmp.path().join("library");
        let mut store = SqliteStore::open(&file)?;
        let db = Connection::open(&file)?;
        let other = Connection::open(tmp.path().join("other"))?;
        db.execute_batch("BEGIN IMMEDIATE")?;
        store.db.busy_timeout(Duration::ZERO)?;
        assert!(store.move_to_trash(&[]).is_err());
        assert!(!super::waiting(&db));

        store.db.busy_timeout(Duration::from_secs(5))?;
        let job = std::thread::spawn(move || store.move_to_trash(&[]).is_ok());
        let start = Instant::now();
        while !super::waiting(&db) && start.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(super::waiting(&db));
        assert!(!super::waiting(&other));
        db.execute_batch("ROLLBACK")?;
        super::yield_to_foreground(&db);
        assert!(!super::waiting(&db));
        assert_eq!(job.join().ok(), Some(true));
        Ok(())
    }
}
