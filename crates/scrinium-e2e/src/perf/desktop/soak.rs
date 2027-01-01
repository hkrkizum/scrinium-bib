//! T01 wall-clock observations remain independent of UI operation duration.
use super::{actions::Screen, sample};
use crate::{
    environment::Result,
    perf::{lifetime::phase, session::Session},
};
use serde_json::{Value, json};
use std::{
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant},
};

const N: usize = 721;
const PERIOD: u64 = 10;

fn sample_trace(
    start: Instant,
    session: &Mutex<Session>,
    done: &AtomicUsize,
    stop: Receiver<()>,
) -> Result<Vec<Value>> {
    let mut rows = Vec::with_capacity(N);
    for slot in 0..N {
        let target = start + Duration::from_secs(slot as u64 * PERIOD);
        match stop.recv_timeout(target.saturating_duration_since(Instant::now())) {
            Err(RecvTimeoutError::Timeout) => (),
            _ => return Err("Cancelled continuous observations".into()),
        }
        let mut row = sample(session)?;
        row["operations"] = json!(done.load(Ordering::Relaxed));
        row["phase"] = json!(phase(
            row["elapsed_seconds"]
                .as_f64()
                .ok_or("missing session time")?
        ));
        rows.push(row);
    }
    Ok(rows)
}

fn operate(
    screen: &Screen<'_>,
    start: Instant,
    done: &AtomicUsize,
    failed: Receiver<String>,
) -> Result {
    let pause = |duration: Duration| -> Result {
        match failed.recv_timeout(duration) {
            Err(RecvTimeoutError::Timeout) => Ok(()),
            Err(RecvTimeoutError::Disconnected) => Err("Continuous sampler ended early".into()),
            Ok(error) => Err(error.into()),
        }
    };
    for cycle in 0..18 {
        let slot = start + Duration::from_secs(900 + cycle * 300);
        pause(slot.saturating_duration_since(Instant::now()))?;
        while slot.elapsed() < Duration::from_secs(250) {
            screen.search()?;
            screen.pdf()?;
            screen.research()?;
            if !screen.home()? || slot.elapsed() > Duration::from_secs(300) {
                return Err("Continuous operation timed out".into());
            }
            done.fetch_add(1, Ordering::Relaxed);
            pause(Duration::from_secs(5))?;
        }
    }
    Ok(())
}

pub(super) fn run(screen: &Screen<'_>, session: &Mutex<Session>) -> Result<(usize, Vec<Value>)> {
    let done = AtomicUsize::new(0);
    let (cancel, stop) = mpsc::channel();
    let (notify, failed) = mpsc::channel();
    session.lock().map_err(|_| "session lock")?.restart_clock();
    let start = Instant::now();
    thread::scope(|scope| {
        let counter = &done;
        let sampler = scope.spawn(move || {
            let result = sample_trace(start, session, counter, stop).map_err(|e| e.to_string());
            if let Err(message) = &result {
                // The operation may already have failed and closed its notification channel.
                let _ = notify.send(message.clone());
            }
            result
        });
        let actions = operate(screen, start, &done, failed);
        if actions.is_err() {
            // The sampler may itself have returned the original error.
            let _ = cancel.send(());
        }
        let result = sampler.join().map_err(|_| "continuous sampler failed")?;
        actions?;
        let rows = result?;
        if rows.len() != N {
            return Err("Incomplete continuous observations".into());
        }
        Ok((done.load(Ordering::Relaxed), rows))
    })
}
