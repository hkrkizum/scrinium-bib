//! Saved manuscript changes only. The task owns the OS watcher and dies with its panel.
mod events;

use super::*;
use std::time::Instant;

fn settle_delay(last: Instant) -> Duration {
    Duration::from_millis(120).saturating_sub(last.elapsed())
}

const RETRY: Duration = Duration::from_secs(10);
const SAFETY_CHECK: Duration = Duration::from_secs(60);

#[derive(Default)]
struct Schedule {
    retry_at: Option<Instant>,
    verify_at: Option<Instant>,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Tick {
    install: bool,
    verify: bool,
}

impl Schedule {
    fn poll(&mut self, now: Instant) -> Tick {
        let retry = self.retry_at.is_some_and(|when| now >= when);
        let install = retry || self.verify_at.is_none();
        let verify = retry || self.verify_at.is_some_and(|when| now >= when);
        if install {
            self.retry_at = None;
        }
        if install || verify {
            self.verify_at = Some(now + SAFETY_CHECK);
        }
        Tick { install, verify }
    }

    fn failed(&mut self, now: Instant) {
        self.retry_at = Some(now + RETRY);
    }
}

/// Retains one subscription per preview window.
#[derive(Default)]
pub(super) struct Watch {
    path: PathBuf,
    schedule: Schedule,
    _task: Option<gpui::Task<()>>,
}

impl Watch {
    /// Return true when content must be checked even with identical metadata.
    pub(super) fn listen(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Panel>,
    ) -> bool {
        if self.path != path {
            self.path = path.to_owned();
            self.schedule = Schedule::default();
        }
        let tick = self.schedule.poll(Instant::now());
        if !tick.install {
            return tick.verify;
        }
        let source = self.path.clone();
        let (tx, rx) = async_channel::bounded(1);
        let install = cx.background_spawn(async move { events::subscribe(&source, tx) });
        let path = self.path.clone();
        self._task = Some(cx.spawn_in(window, async move |panel, cx| {
            let guard = install.await;
            while guard.is_some()
                && let Ok(mut last) = rx.recv().await
            {
                let marked = panel.update_in(cx, |this, _, cx| {
                    if this.source.as_ref() != Some(&path) || this.session.mode != Mode::Auto {
                        return false;
                    }
                    this.session.changed_on_disk();
                    this.pages.supersede(cx);
                    // Do not miss a replacement preserving both length and mtime.
                    this.observed = None;
                    if !this.locked {
                        this.notify(label("reading"), false, cx);
                    }
                    true
                });
                if !matches!(marked, Ok(true)) {
                    continue;
                }
                loop {
                    let delay = settle_delay(last);
                    cx.background_executor().timer(delay).await;
                    let Ok(next) = rx.try_recv() else { break };
                    last = next;
                }
                // The document window can be closed during the debounce timer.
                let _ = panel.update_in(cx, |this, window, cx| {
                    if this.source.as_ref() == Some(&path) {
                        this.session.settled();
                        if this.session.due() {
                            this.read(Trigger::Poll, window, cx);
                        }
                    }
                });
            }
            // A failed install or disconnected event source needs a new
            // subscription. A closed panel no longer needs a retry.
            let _ = panel.update_in(cx, |this, _, _| {
                if this.watch.path == path {
                    this.watch.schedule.failed(Instant::now());
                }
            });
        }));
        tick.verify
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_watcher_retries_at_intervals_and_recovers_without_an_event() {
        let mut schedule = Schedule::default();
        let start = Instant::now();
        assert_eq!(
            schedule.poll(start),
            Tick {
                install: true,
                verify: false
            }
        );
        schedule.failed(start);
        for seconds in [1, 3, 9] {
            assert_eq!(
                schedule.poll(start + Duration::from_secs(seconds)),
                Tick::default()
            );
        }
        for seconds in [10, 20] {
            let now = start + Duration::from_secs(seconds);
            assert_eq!(
                schedule.poll(now),
                Tick {
                    install: true,
                    verify: true
                }
            );
            if seconds == 10 {
                schedule.failed(now);
            }
        }
        // The second retry succeeded; a quiet watcher should not be reinstalled.
        assert_eq!(
            schedule.poll(start + Duration::from_secs(30)),
            Tick::default()
        );
        assert_eq!(
            schedule.poll(start + Duration::from_secs(80)),
            Tick {
                install: false,
                verify: true
            }
        );
    }

    #[test]
    fn a_lost_watcher_after_success_rearms_the_fallback() {
        let mut schedule = Schedule::default();
        let start = Instant::now();
        assert!(schedule.poll(start).install);
        assert!(!schedule.poll(start + Duration::from_secs(59)).verify);
        let lost = start + Duration::from_secs(60);
        assert!(schedule.poll(lost).verify);
        schedule.failed(lost);
        assert_eq!(
            schedule.poll(lost + RETRY),
            Tick {
                install: true,
                verify: true
            }
        );
    }
}

#[cfg(test)]
#[test]
fn ordinary_save_settles_before_a_fifth_of_the_preview_budget() {
    let start = std::time::Instant::now();
    let delay = settle_delay(start);
    assert!(delay > std::time::Duration::from_millis(50));
    assert!(delay < std::time::Duration::from_millis(200));
    assert!(settle_delay(start - std::time::Duration::from_secs(1)).is_zero());
}
