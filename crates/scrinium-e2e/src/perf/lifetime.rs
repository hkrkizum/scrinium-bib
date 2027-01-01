//! Count only lifetime events recorded in an isolated desktop session.
use crate::environment::Result;
use std::{fs, path::Path};

/// Activity counters in a single process. The baseline may include live subscriptions.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lifetime {
    /// Number of subscriptions not yet released.
    pub live: i64,
    /// Total request count.
    pub requests: i64,
    /// Completed export checks.
    pub exports: i64,
    /// Total subscription acquisitions, including reattachments.
    pub attached: i64,
}

impl Lifetime {
    /// Consume a single event, rejecting malformed traces and extra releases.
    pub fn add(&mut self, event: &str) -> Result {
        match event {
            "+subscription" => {
                self.live += 1;
                self.attached += 1;
            }
            "-subscription" if self.live > 0 => self.live -= 1,
            "-subscription" => return Err("Duplicate subscription release".into()),
            "request" => self.requests += 1,
            "exports" => self.exports += 1,
            _ => return Err("Unknown lifetime event".into()),
        }
        Ok(())
    }

    /// Read the whole private trace. A missing file cannot prove a clean shutdown.
    pub fn read(path: &Path) -> Result<Self> {
        let mut events = Self::default();
        for s in fs::read_to_string(path)?.lines() {
            events.add(s)?;
        }
        Ok(events)
    }
}

/// The two-hour observation schedule includes fifteen minutes of idle time at each end.
pub fn phase(seconds: f64) -> &'static str {
    if seconds < 900. {
        "initial"
    } else if seconds < 6300. {
        "exercise"
    } else {
        "final"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::environment::Profile;

    #[test]
    fn never_operate_during_idle() {
        assert_eq!(
            [0., 899., 900., 6299., 6300., 7200.].map(phase),
            [
                "initial", "initial", "exercise", "exercise", "final", "final"
            ]
        );
    }

    #[test]
    fn the_last_release_and_reattaching_are_different() -> Result {
        let mut counters = Lifetime::default();
        counters.add("+subscription")?;
        assert_eq!(counters.live, 1);
        counters.add("-subscription")?;
        assert_eq!(counters.live, 0);
        assert!(counters.add("-subscription").is_err());
        counters.add("+subscription")?;
        assert_eq!((counters.live, counters.attached), (1, 2));
        Ok(())
    }

    #[test]
    fn only_named_events_and_balanced_releases_are_accepted() -> Result {
        let profile = Profile::new()?;
        let file = profile.root().join("lifetime.txt");
        assert!(Lifetime::read(&file).is_err());
        fs::write(
            &file,
            b"request\nexports\nrequest\n+subscription\n+subscription\n-subscription\n",
        )?;
        let events = Lifetime::read(&file)?;
        assert_eq!(
            (
                events.live,
                events.attached,
                events.requests,
                events.exports
            ),
            (1, 2, 2, 1)
        );
        for bad in [
            "unknown",
            "request\n\nexports",
            "-subscription\n+subscription",
            "+subscription\n-subscription\n-subscription",
        ] {
            fs::write(&file, bad)?;
            assert!(Lifetime::read(&file).is_err(), "{bad}");
        }
        Ok(())
    }
}
