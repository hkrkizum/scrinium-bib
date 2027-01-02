//! Interleave visible page work and cancellable text search on one PDF process.
//! The client provides pixel buffers so their allocation stays on the display thread.
use super::{Failure, Process, RenderTarget, Reply, Request, Session, queue};
use std::{
    path::PathBuf,
    sync::{Arc, Weak},
};

pub struct Stream {
    pub commands: queue::Sender,
    pub events: async_channel::Receiver<ReaderEvent>,
    pub reserved: std::sync::mpsc::Sender<PixelBuffer>,
}

/// Dropping the stream disconnects work, pending events and buffer reservations.
/// The owner can also stop the current operation immediately using the process handle.
pub fn launch(source: Source, process: Process) -> Result<Stream, Failure> {
    let (commands, requests) = queue::channel();
    let (tx, events) = async_channel::bounded(1);
    let (reserved, buffers) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("pdf".into())
        .spawn(move || {
            if let Err(error) = serve_requests(source, &process, requests, &tx, buffers) {
                // The client may already have dropped the stream.
                let _ = tx.send_blocking(ReaderEvent::Reply((
                    0,
                    RenderTarget::default(),
                    Reply::Failed(error),
                    Vec::new(),
                )));
            }
            process.stop();
        })
        .map_err(|_| Failure::Stopped)?;
    Ok(Stream {
        commands,
        events,
        reserved,
    })
}

pub type Response = (usize, RenderTarget, Reply, Vec<u8>);
pub type PixelBuffer = Result<Vec<u8>, Failure>;

pub enum ReaderEvent {
    Reserve(usize),
    Reply(Response),
    Found(Weak<()>, Option<usize>),
}

// The reader handles one page at a time. The reply sender belongs only to
// the UI task, so closing the window cancels even a queued reservation.
fn reserve_pixels(
    events: &async_channel::Sender<ReaderEvent>,
    buffers: &std::sync::mpsc::Receiver<PixelBuffer>,
    bytes: usize,
) -> PixelBuffer {
    events
        .send_blocking(ReaderEvent::Reserve(bytes))
        .map_err(|_| Failure::Stopped)?;
    buffers
        .recv_timeout(std::time::Duration::from_secs(45))
        .map_err(|_| Failure::Stopped)?
}

// Keep the search cursor in the parent. A new viewport request can run
// between any two pages, without duplicating the PDF in another process.
struct Search {
    token: Weak<()>,
    term: String,
    pages: std::ops::Range<usize>,
}

impl Search {
    fn new(token: Weak<()>, term: String, start: usize, count: usize) -> Self {
        let start = start.checked_rem(count).unwrap_or(0);
        Self {
            token,
            term,
            pages: start..start.saturating_add(count),
        }
    }

    fn next(&mut self) -> Option<Request> {
        if self.token.strong_count() == 0 {
            return None;
        }
        Some(Request::Find {
            term: self.term.clone(),
            start: self.pages.next()?,
        })
    }
}

pub fn current_search(token: &Weak<()>, active: &Option<Arc<()>>) -> bool {
    active
        .as_ref()
        .is_some_and(|id| token.ptr_eq(&Arc::downgrade(id)))
}

#[derive(Clone)]
pub enum Source {
    Local(PathBuf),
    Verified(Arc<[u8]>),
}

impl Source {
    pub fn embedded(&self) -> bool {
        matches!(self, Self::Verified(_))
    }
}

fn serve_requests(
    source: Source,
    process: &Process,
    requests: queue::Receiver,
    events: &async_channel::Sender<ReaderEvent>,
    buffers: std::sync::mpsc::Receiver<PixelBuffer>,
) -> Result<(), Failure> {
    let mut session = match source {
        Source::Local(path) => Session::start(&path, process)?,
        Source::Verified(bytes) => Session::from_bytes(&bytes, process)?,
    };
    events
        .send_blocking(ReaderEvent::Reply((
            0,
            RenderTarget::default(),
            Reply::Ready(session.count),
            Vec::new(),
        )))
        .map_err(|_| Failure::Stopped)?;
    let mut pending: Option<Search> = None;
    loop {
        let command = if let Some(search) = pending.as_mut() {
            match requests.try_recv() {
                Ok(command) => command,
                Err(async_channel::TryRecvError::Closed) => break,
                Err(async_channel::TryRecvError::Empty) => {
                    let Some(page) = search.next() else {
                        pending = None;
                        continue;
                    };
                    let (Reply::Found(found), _) =
                        session.request(page, |_| Err(Failure::Stopped))?
                    else {
                        return Err(Failure::Damaged);
                    };
                    if found.is_some() || search.pages.is_empty() {
                        if events
                            .send_blocking(ReaderEvent::Found(search.token.clone(), found))
                            .is_err()
                        {
                            break;
                        }
                        pending = None;
                    }
                    continue;
                }
            }
        } else if let Ok(command) = requests.recv_blocking() {
            command
        } else {
            break;
        };
        let (request, token) = command;
        if token.strong_count() == 0 {
            continue;
        }
        let (index, target) = match &request {
            Request::Page { index, target } => (*index, *target),
            Request::Tile { index, .. } => (*index, RenderTarget::default()),
            Request::Extract { .. } => return Err(Failure::Damaged),
            Request::Find { term, start } => {
                pending = Some(Search::new(token, term.clone(), *start, session.count));
                continue;
            }
        };
        let (result, pixels) =
            session.request(request, |bytes| reserve_pixels(events, &buffers, bytes))?;
        if token.strong_count() > 0
            && events
                .send_blocking(ReaderEvent::Reply((index, target, result, pixels)))
                .is_err()
        {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn search_stops_on_cancel_and_rejects_a_late_hit_after_restart() {
        let original = Arc::new(());
        let token = Arc::downgrade(&original);
        let mut active = Some(original);
        let mut search = Search::new(token.clone(), "query".into(), 2, 4);
        assert!(matches!(
            search.next(),
            Some(Request::Find { start: 2, .. })
        ));
        assert!(current_search(&token, &active));
        active = Some(Arc::new(()));
        assert!(search.next().is_none());
        assert!(!current_search(&token, &active));
        assert!(!current_search(&token, &None));
    }

    #[test]
    fn search_wraps_once_and_returns_control_between_pages() {
        let active = Arc::new(());
        let mut search = Search::new(Arc::downgrade(&active), "key".into(), 2, 3);
        for expected in [2, 0, 1] {
            assert!(
                matches!(search.next(), Some(Request::Find { start, .. }) if start % 3 == expected)
            );
        }
        assert!(search.next().is_none());
    }

    #[test]
    fn closing_a_reader_cancels_pending_pixel_reservations() -> Result<(), Failure> {
        let (tx, rx) = async_channel::bounded(1);
        let (reserved, buffers) = std::sync::mpsc::channel::<PixelBuffer>();
        let reader = std::thread::spawn(move || reserve_pixels(&tx, &buffers, 4096));
        let event = rx.recv_blocking().map_err(|_| Failure::Stopped)?;
        assert!(matches!(event, ReaderEvent::Reserve(4096)));
        drop(reserved);
        assert_eq!(
            reader.join().map_err(|_| Failure::Stopped)?,
            Err(Failure::Stopped)
        );
        Ok(())
    }

    #[test]
    fn no_pages_means_no_search_or_remainder_by_zero() {
        let active = Arc::new(());
        let mut search = Search::new(Arc::downgrade(&active), "key".into(), usize::MAX, 0);
        assert!(search.next().is_none());
    }

    #[test]
    fn headless_reader_reports_an_unreadable_source_and_closes() -> Result<(), Failure> {
        let stream = launch(Source::Local(PathBuf::new()), Process::default())?;
        assert!(matches!(
            stream.events.recv_blocking(),
            Ok(ReaderEvent::Reply((0, _, Reply::Failed(_), _)))
        ));
        assert!(stream.events.recv_blocking().is_err());
        Ok(())
    }
}
