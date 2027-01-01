//! User workflows. Screen details belong in pages.
use crate::{
    driver::Desktop,
    environment::Result,
    pages::{self, Work},
};
use std::time::Duration;

/// Matched subset of library.references, never credited as a full-suite pass.
pub fn pilot(d: &Desktop, case: &str) -> Result {
    d.scenario("library.pilot");
    let a = Work("alpine", "ridge");
    let b = Work("boreal", "forest");
    let (ridge, forest) = d.start(None, |d| {
        pages::ready(d)?;
        if case == "pilot-exit" {
            d.interrupt()?;
            d.wait("unexpected exit", || Ok(false))?;
        }
        if case == "pilot-timeout" {
            d.wait_for("forced deadline", Duration::from_millis(200), || Ok(false))?;
        }
        let ridge = a.register(d)?;
        pages::new_work(d)?;
        let forest = b.register(d)?;
        if ridge == forest {
            return Err("duplicate citation identity".into());
        }
        Ok((ridge, forest))
    })?;
    d.start(Some(&d.db), |d| {
        a.persisted(d, &ridge)?;
        b.persisted(d, &forest)?;
        if case == "pilot-wrong" {
            a.search(d, &forest, Duration::from_secs(1))?;
        }
        a.search(d, &ridge, Duration::from_secs(25))?;
        b.search(d, &forest, Duration::from_secs(25))
    })?;
    println!("PASS library.pilot");
    Ok(())
}
