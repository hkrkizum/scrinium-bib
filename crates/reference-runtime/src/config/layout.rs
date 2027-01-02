//! Durable list preferences shared by desktop and headless clients.
use super::{SavedList, legacy, update};
use async_channel::{Receiver, Sender, bounded};
pub use reference_domain::LabelKind;
use std::{
    io,
    path::Path,
    thread::{self, JoinHandle},
};

/// Merge pane and column preferences with the most recently committed sidebar.
pub fn save(db: &Path, mut next: SavedList) -> io::Result<()> {
    update(db, |cfg| {
        if let Some(latest) = cfg.list.take() {
            next.collection_order = latest.collection_order;
            next.tag_order = latest.tag_order;
        } else {
            legacy::list(db)?;
            next.collection_order.clear();
            next.tag_order.clear();
        }
        cfg.list = Some(next);
        Ok(false)
    })
}

/// Change exactly one label order, rejecting a stale window's selection.
pub fn reorder(db: &Path, shown: &SavedList, kind: LabelKind, next: Vec<i64>) -> io::Result<()> {
    update(db, |cfg| {
        if cfg.list.is_none() {
            legacy::list(db)?;
        }
        let list = cfg.list.get_or_insert_with(|| shown.clone());
        let (disk, original) = match kind {
            LabelKind::Collection => (&mut list.collection_order, &shown.collection_order),
            LabelKind::Tag => (&mut list.tag_order, &shown.tag_order),
        };
        if disk != original {
            return Err(io::Error::other("sidebar order has changed"));
        }
        *disk = next;
        Ok(false)
    })
}

enum Job {
    Save(SavedList),
    Flush(std::sync::mpsc::Sender<io::Result<()>>),
}

/// One owner and one replaceable pending snapshot per open library window.
/// Closing the window drains the final write before returning.
pub struct Writer {
    jobs: Sender<Job>,
    thread: Option<JoinHandle<()>>,
}

impl Writer {
    /// Report failed saves even if the user never requests a flush.
    pub fn start(db: &Path) -> io::Result<(Self, Receiver<()>)> {
        let path = db.to_owned();
        let (jobs, pending) = bounded(1);
        let (failed, events) = bounded(1);
        let thread = thread::Builder::new()
            .name("library-layout".into())
            .spawn(move || {
                let mut last = Ok(());
                while let Ok(job) = pending.recv_blocking() {
                    match job {
                        Job::Save(layout) => {
                            last = save(&path, layout);
                            if last.is_err() {
                                // One pending warning suffices; the view may already be closed.
                                let _ = failed.try_send(());
                            }
                        }
                        Job::Flush(reply) => {
                            // A disconnected caller no longer needs the result.
                            let _ = reply.send(std::mem::replace(&mut last, Ok(())));
                        }
                    }
                }
            })?;
        Ok((
            Self {
                jobs,
                thread: Some(thread),
            },
            events,
        ))
    }

    /// Replace only a pending snapshot; the active write completes first.
    pub fn submit(&mut self, layout: SavedList) -> io::Result<()> {
        self.jobs
            .force_send(Job::Save(layout))
            .map(drop)
            .map_err(|_| io::ErrorKind::BrokenPipe.into())
    }

    /// Wait before replacing a layout with a saved view. Exclusive access
    /// prevents a subsequent submit from evicting this barrier.
    pub fn flush(&mut self) -> io::Result<()> {
        let (tx, rx) = std::sync::mpsc::channel();
        self.jobs
            .send_blocking(Job::Flush(tx))
            .map_err(|_| io::ErrorKind::BrokenPipe)?;
        rx.recv().map_err(|_| io::ErrorKind::BrokenPipe)?
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        self.jobs.close();
        if let Some(thread) = self.thread.take() {
            // Drop has no caller to receive a worker failure.
            let _ = thread.join();
        }
    }
}
