//! One bounded queue per open library. No polling of databases or output files.
use async_channel::{Receiver, Sender};
use reference_domain::ReferenceId;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

type Listeners = Mutex<Vec<(PathBuf, Sender<()>)>>;
static ATTACHMENTS: Listeners = Mutex::new(Vec::new());
static EXPORTS: Mutex<Vec<Subscriber>> = Mutex::new(Vec::new());

/// A bounded union of committed changes. If exact scope is unavailable,
/// consumers re-evaluate all outputs instead of silently dropping a change.
#[derive(Default)]
pub(crate) struct Batch {
    pub all: bool,
    pub papers: HashSet<ReferenceId>,
    pub attachments: HashSet<ReferenceId>,
}

enum Change {
    All,
    Paper(ReferenceId),
    Attachment(ReferenceId),
}

impl Batch {
    fn add(&mut self, change: &Change) {
        if self.all {
            return;
        }
        match change {
            Change::All => self.all = true,
            Change::Paper(id) => {
                self.papers.insert(*id);
            }
            Change::Attachment(id) => {
                self.attachments.insert(*id);
            }
        }
        if self.all || self.papers.len() + self.attachments.len() > 1024 {
            *self = Self {
                all: true,
                ..Self::default()
            };
        }
    }
}

struct Subscriber {
    database: PathBuf,
    notify: Sender<()>,
    pending: Arc<Mutex<Batch>>,
}

pub(crate) struct Subscription {
    pub events: Receiver<()>,
    pending: Arc<Mutex<Batch>>,
}

impl Subscription {
    pub(crate) fn take(&self) -> Batch {
        // Drain the signal under the same lock as the union. A commit that
        // races the handoff will always schedule another refresh.
        let mut batch = self.pending.lock().unwrap_or_else(|p| p.into_inner());
        while self.events.try_recv().is_ok() {}
        std::mem::take(&mut batch)
    }
}

pub(crate) fn subscribe(db: &Path) -> Subscription {
    let (notify, events) = async_channel::bounded(1);
    let pending = Arc::new(Mutex::new(Batch::default()));
    let mut listeners = EXPORTS.lock().unwrap_or_else(|p| p.into_inner());
    listeners.retain(|s| !s.notify.is_closed());
    listeners.push(Subscriber {
        database: db.to_owned(),
        notify,
        pending: pending.clone(),
    });
    Subscription { events, pending }
}

fn record(db: &Path, change: Change) {
    let mut listeners = EXPORTS.lock().unwrap_or_else(|p| p.into_inner());
    listeners.retain(|listener| {
        if listener.database == db {
            let mut batch = listener.pending.lock().unwrap_or_else(|p| p.into_inner());
            batch.add(&change);
            let _ = listener.notify.try_send(());
        }
        !listener.notify.is_closed()
    });
}

pub(crate) fn paper_changed(db: &Path, id: ReferenceId) {
    record(db, Change::Paper(id))
}
pub(crate) fn attachment_changed(db: &Path, id: ReferenceId) {
    record(db, Change::Attachment(id))
}
pub(crate) fn changed(db: &Path) {
    record(db, Change::All)
}

pub(crate) fn watch_attachments(db: &Path) -> Receiver<()> {
    listen(&ATTACHMENTS, db)
}
pub(crate) fn attachments(db: &Path) {
    notify(&ATTACHMENTS, db)
}

fn listen(list: &Listeners, db: &Path) -> Receiver<()> {
    let (sender, receiver) = async_channel::bounded(1);
    if let Ok(mut listeners) = list.lock() {
        listeners.retain(|(_, channel)| !channel.is_closed());
        listeners.push((db.to_owned(), sender));
    }
    receiver
}

fn notify(list: &Listeners, db: &Path) {
    if let Ok(mut listeners) = list.lock() {
        listeners.retain(|(path, sender)| {
            if path == db {
                // A queued event already includes the latest committed state.
                let _ = sender.try_send(());
            }
            !sender.is_closed()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn committed_changes_are_coalesced_and_failed_changes_do_not_schedule_an_export()
    -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("library.sqlite3");
        let inbox = subscribe(&db);
        changed(&dir.path().join("second.sqlite3"));
        assert!(
            crate::config::update_library(&db, |_| Err(std::io::ErrorKind::InvalidInput.into()))
                .is_err()
        );
        assert!(inbox.events.is_empty());
        crate::config::update_library(&db, |_| Ok(()))?;
        assert!(!inbox.events.is_empty());
        changed(&db);
        assert_eq!(inbox.events.len(), 1);
        Ok(())
    }

    #[test]
    fn bursts_accumulate_ids_until_every_subscriber_takes_its_own_snapshot() {
        let db = Path::new("coalesced-paper-test");
        let first = subscribe(db);
        let second = subscribe(db);
        paper_changed(db, ReferenceId(1));
        paper_changed(db, ReferenceId(2));
        attachment_changed(db, ReferenceId(3));
        assert_eq!(first.events.len(), 1);
        let batch = first.take();
        assert_eq!(batch.papers.len(), 2);
        assert!(batch.attachments.contains(&ReferenceId(3)));
        assert!(first.events.is_empty());
        paper_changed(db, ReferenceId(4));
        assert_eq!(second.take().papers.len(), 3);
        assert_eq!(first.take().papers.len(), 1);
        for i in 1..=1025 {
            paper_changed(db, ReferenceId(i));
        }
        assert!(first.take().all);
        changed(db);
        paper_changed(db, ReferenceId(1));
        assert!(first.take().all);
    }
}
