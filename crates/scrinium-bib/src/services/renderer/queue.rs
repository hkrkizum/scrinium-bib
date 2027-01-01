//! Only viewport reads can be discarded. An expired owner will never use its reply.
use super::{Failure, Request};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, Weak},
};

type Job = (Request, Weak<()>);
type Jobs = Arc<Mutex<VecDeque<Job>>>;

// Two visible pages with at most 20 tiles each, the page requests and
// one live search. Reserve headroom for viewport transitions.
const LIMIT: usize = 64;

pub(crate) struct Sender(Jobs, async_channel::Sender<()>);
pub(crate) struct Receiver(Jobs, async_channel::Receiver<()>);

pub(crate) fn channel() -> (Sender, Receiver) {
    let (tx, rx) = async_channel::bounded(1);
    let jobs = Jobs::default();
    (Sender(jobs.clone(), tx), Receiver(jobs, rx))
}

impl Sender {
    pub(crate) fn try_send(&self, job: Job) -> Result<(), Failure> {
        let mut jobs = self.0.lock().map_err(|_| Failure::Stopped)?;
        jobs.retain(|(_, owner)| owner.strong_count() > 0);
        if jobs.len() >= LIMIT {
            return Err(Failure::TooLarge);
        }
        jobs.push_back(job);
        match self.1.try_send(()) {
            Ok(()) | Err(async_channel::TrySendError::Full(_)) => Ok(()),
            Err(_) => Err(Failure::Stopped),
        }
    }
}
impl Receiver {
    fn next(&self) -> Option<Job> {
        self.0.lock().ok()?.pop_front()
    }
    pub(crate) fn try_recv(&self) -> Result<Job, async_channel::TryRecvError> {
        loop {
            if let Some(job) = self.next() {
                return Ok(job);
            }
            self.1.try_recv()?;
        }
    }
    pub(crate) fn recv_blocking(&self) -> Result<Job, async_channel::RecvError> {
        loop {
            if let Some(job) = self.next() {
                return Ok(job);
            }
            self.1.recv_blocking()?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn perf_stalled_viewport_discards_cancelled_jobs_without_losing_live_work()
    -> Result<(), Failure> {
        let (tx, rx) = channel();
        let submit = |i, token: &Arc<()>| {
            tx.try_send((
                Request::Find {
                    term: String::new(),
                    start: i,
                },
                Arc::downgrade(token),
            ))
        };
        let owner = Arc::new(());
        submit(1, &owner)?;
        for i in 2..5000 {
            submit(i, &Arc::new(()))?;
        }
        submit(5000, &owner)?;
        assert!(matches!(
            rx.try_recv(),
            Ok((Request::Find { start: 1, .. }, _))
        ));
        assert!(matches!(
            rx.recv_blocking(),
            Ok((Request::Find { start: 5000, .. }, _))
        ));
        assert!(rx.try_recv().is_err());
        for i in 0..LIMIT {
            submit(i, &owner)?;
        }
        assert_eq!(submit(0, &owner), Err(Failure::TooLarge));
        drop(owner);
        submit(11, &Arc::new(()))?;
        assert!(matches!(
            rx.try_recv(),
            Ok((Request::Find { start: 11, .. }, _))
        ));
        drop(tx);
        assert!(rx.recv_blocking().is_err());
        Ok(())
    }
}
