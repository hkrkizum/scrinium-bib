//! Observe five independent Word comparisons in one application process.
use crate::{driver::Desktop, environment::Result, pages::manuscripts::show_document};
use serde_json::{Value, json};

use super::{lifetime::Lifetime, session::Session};
use crate::documents::manuscripts::native;
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, fs, time::Duration};

fn check_session(windows: &[(String, String)], closed: &Value) -> Result {
    let handles = windows.iter().map(|(id, _)| id).collect::<BTreeSet<_>>();
    let labels = windows
        .iter()
        .map(|(_, title)| title)
        .collect::<BTreeSet<_>>();
    if windows.len() != 5
        || handles.len() != 5
        || labels.len() != 5
        || ["unreaped_children", "descendants", "live"]
            .iter()
            .any(|key| closed[*key] != 0)
        || !closed["app_mib"].is_number()
    {
        return Err(format!(
            "Expected five distinct windows and full cleanup, got {windows:?}, {closed}"
        )
        .into());
    }
    Ok(())
}

/// Report the application, direct children and entire process tree separately.
pub fn memory_row(mut row: Value) -> Result<Value> {
    let bytes = row["anon_bytes"]
        .as_u64()
        .ok_or("Missing application memory")?;
    let mib = |n: u64| n as f64 / 1_048_576.;
    row["app_mib"] = json!(mib(bytes));
    for (field, key) in [
        ("total_mib", "direct_child_anon_bytes"),
        ("tree_mib", "child_tree_anon_bytes"),
    ] {
        row[field] = match row[key].as_u64() {
            Some(n) => json!(
                (mib(bytes.checked_add(n).ok_or("Invalid resident memory")?) * 10.)
                    .round_ties_even()
                    / 10.
            ),
            None => Value::Null,
        };
    }
    Ok(row)
}

fn focus(d: &Desktop, target: &str) -> Result {
    for _ in 0..6 {
        let before = d.window()?;
        if before == target {
            return Ok(());
        }
        d.key(&["alt+j"])?;
        d.wait("next window", || Ok(d.window()? != before))?;
    }
    Err(format!("Missing manuscript window {target}").into())
}

/// Measure one private session, hash each original and verify every retained comparison on close.
pub fn measure(d: &Desktop) -> Result<Value> {
    let trace = d.home().join("lifetime.txt");
    let name = trace.to_str().ok_or("Invalid lifetime trace path")?;
    d.start_with_env(None, &[("SCRINIUM_PERF_TRACE", name)], |d| {
        let library = d.window()?;
        let mut monitor = Session::new(d.app_pid()?)?;
        d.wait("initial export check", || {
            Ok(trace.exists() && Lifetime::read(&trace)?.exports > 0)
        })?;
        let baseline = Lifetime::read(&trace)?.live;
        let mut observe = || -> Result<Value> {
            let mut row = memory_row(monitor.sample()?)?;
            row["live"] = json!(Lifetime::read(&trace)?.live - baseline);
            Ok(row)
        };
        let mut samples = vec![observe()?];
        let mut windows = vec![];
        let mut originals = vec![];
        for i in 0..5 {
            focus(d, &library)?;
            let path = d.home().join(format!("study-{i}.docx"));
            let title = format!("Study {i} atlas");
            let source = native(&title)?;
            fs::write(&path, &source)?;
            originals.push((path.clone(), Sha256::digest(source)));
            show_document(d, &library, &path, &title)?;
            windows.push((d.window()?, title));
            samples.push(observe()?);
        }
        for (handle, title) in windows.iter().rev() {
            focus(d, handle)?;
            d.copy("no selection")?;
            d.wait("matching manuscript", || {
                if d.window()? != *handle {
                    return Err("Manuscript lost focus".into());
                }
                if d.clipboard()?.contains(title) {
                    return Ok(true);
                }
                d.click(913, 267)?;
                d.key(&["ctrl+a", "ctrl+c"])?;
                Ok(false)
            })?;
            d.key(&["Escape"])?;
            d.wait("closed manuscript", || Ok(d.window()? != *handle))?;
        }
        d.wait("library only", || Ok(d.window()? == library))?;
        // The one- and five-second observations are prescribed measurement points.
        std::thread::sleep(Duration::from_secs(1));
        let immediate = observe()?;
        std::thread::sleep(Duration::from_secs(4));
        let closed = observe()?;
        check_session(&windows, &closed)?;
        for (path, expected) in originals {
            if Sha256::digest(fs::read(&path)?) != expected {
                return Err(format!("Comparison changed {}", path.display()).into());
            }
        }
        Ok(json!({"case":"five-docx","opened":samples,"after_1s":immediate,"after_5s":closed}))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinct_previews_and_complete_shutdown_are_required() -> Result {
        let windows = (0..5)
            .map(|i| (format!("window{i}"), format!("atlas{i}")))
            .collect::<Vec<_>>();
        let closed = json!({"descendants":0,"unreaped_children":0,"live":0,"app_mib":120});
        check_session(&windows, &closed)?;
        assert!(check_session(&windows[..4], &closed).is_err());
        for (id, title) in [
            ("window0", "atlas5"),
            ("window5", "atlas0"),
            ("window0", "atlas0"),
        ] {
            let mut copy = windows.clone();
            copy[4] = (id.into(), title.into());
            assert!(check_session(&copy, &closed).is_err());
        }
        for key in ["descendants", "live", "unreaped_children", "app_mib"] {
            let mut bad = closed.clone();
            bad[key] = if key == "app_mib" {
                Value::Null
            } else {
                json!(1)
            };
            assert!(check_session(&windows, &bad).is_err(), "{key}");
            bad[key] = Value::Null;
            assert!(check_session(&windows, &bad).is_err(), "{key}");
        }
        Ok(())
    }

    #[test]
    fn retain_direct_and_descendant_totals_separately() -> Result {
        let row = memory_row(
            json!({"anon_bytes":9*1048576,"direct_child_anon_bytes":2*1048576,"child_tree_anon_bytes":3*1048576}),
        )?;
        assert_eq!(row["app_mib"], 9.);
        assert_eq!(row["total_mib"], 11.);
        assert_eq!(row["tree_mib"], 12.);
        let incomplete = memory_row(
            json!({"anon_bytes":1024,"direct_child_anon_bytes":null,"child_tree_anon_bytes":null}),
        )?;
        assert!(incomplete["total_mib"].is_null());
        assert!(incomplete["tree_mib"].is_null());
        assert!(memory_row(json!({"anon_bytes":null})).is_err());
        Ok(())
    }
}
