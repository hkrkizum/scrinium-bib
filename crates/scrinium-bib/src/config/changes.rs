//! One bounded queue per open library. No polling of databases or output files.
use async_channel::{Receiver, Sender};
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};

type Listeners = Mutex<Vec<(PathBuf, Sender<()>)>>;
static LISTENERS: Listeners = Mutex::new(Vec::new());
static ATTACHMENTS: Listeners = Mutex::new(Vec::new());

pub(crate) fn watch_attachments(db: &Path) -> Receiver<()> {
    listen(&ATTACHMENTS, db)
}
pub(crate) fn attachments(db: &Path) {
    notify(&ATTACHMENTS, db)
}

pub(crate) fn subscribe(db: &Path) -> Receiver<()> {
    listen(&LISTENERS, db)
}
fn listen(list: &Listeners, db: &Path) -> Receiver<()> {
    let (sender, receiver) = async_channel::bounded(1);
    if let Ok(mut listeners) = list.lock() {
        listeners.retain(|(_, channel)| !channel.is_closed());
        listeners.push((db.to_owned(), sender));
    }
    receiver
}

pub(crate) fn changed(db: &Path) {
    notify(&LISTENERS, db)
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
        assert!(inbox.is_empty());
        crate::config::update_library(&db, |_| Ok(()))?;
        assert!(!inbox.is_empty());
        changed(&db);
        assert_eq!(inbox.len(), 1);
        Ok(())
    }
}
