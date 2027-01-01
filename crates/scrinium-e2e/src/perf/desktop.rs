//! Exercise desktop lifetimes using private fixtures, real UI operations and process observations.
mod actions;
mod fixture;
mod soak;
use self::actions::Screen;
use super::{lifetime::Lifetime, session::Session};
use crate::{driver::Desktop, environment::Result, fixtures::read_db};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::Path,
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};

#[derive(PartialEq, Debug)]
enum Edit {
    Authors,
    Import,
}

fn edits(case: &str) -> Result<&'static [Edit]> {
    match case {
        "M02" => Ok(&[Edit::Authors, Edit::Import]),
        "M02-editor" => Ok(&[Edit::Authors]),
        "M02-import" => Ok(&[Edit::Import]),
        _ => Err("Unknown edit diagnostic".into()),
    }
}

struct Plan<'a> {
    case: &'a str,
    cycles: usize,
    idle: Duration,
    control: bool,
}

impl Plan<'_> {
    fn exercise(&self, screen: &Screen<'_>, i: usize) -> Result<&'static str> {
        if self.control {
            return Ok("idle");
        }
        match self.case {
            "L01" => {
                let pin = i % 2 == 1;
                screen.settings(pin)?;
                Ok(if pin {
                    "settings_tab"
                } else {
                    "settings_popup"
                })
            }
            "L02" => {
                screen.research()?;
                Ok("split")
            }
            "L03" => {
                screen.pdf()?;
                Ok("read_pdf")
            }
            case => {
                screen.edit(case)?;
                Ok(match case {
                    "M02" => "edit_and_import",
                    "M02-editor" => "edit_authors",
                    _ => "import_preview",
                })
            }
        }
    }
}

fn sample(session: &Mutex<Session>) -> Result<Value> {
    session.lock().map_err(|_| "session lock")?.sample()
}

fn descendants(row: &Value) -> Result<u64> {
    row["descendants"]
        .as_u64()
        .ok_or_else(|| "missing descendant count".into())
}

#[derive(Default)]
struct Residual {
    workers: u64,
    live: u64,
}

impl Residual {
    fn note(&mut self, row: &Value, delta: i64) -> Result {
        self.workers = self.workers.max(descendants(row)?);
        self.live = self.live.max(delta.unsigned_abs());
        Ok(())
    }

    fn after_close(
        &mut self,
        session: &Mutex<Session>,
        trace: &Path,
        baseline: Lifetime,
        deadline: Instant,
        mut row: Value,
    ) -> Result<(Value, Lifetime)> {
        loop {
            let end = Lifetime::read(trace)?;
            let delta = end.live - baseline.live;
            if (descendants(&row)? == 0 && delta == 0) || Instant::now() >= deadline {
                self.note(&row, delta)?;
                return Ok((row, end));
            }
            thread::sleep(Duration::from_millis(100));
            row = sample(session)?;
        }
    }
}

#[derive(Default)]
struct Series {
    samples: BTreeMap<&'static str, Vec<f64>>,
    operations: usize,
    residual: Residual,
    working: Vec<Value>,
    observations: Vec<Value>,
}

impl Series {
    fn record(&mut self, session: &Mutex<Session>, trace: &Path, baseline: Lifetime) -> Result {
        let closed = Instant::now();
        self.working.push(sample(session)?);
        thread::sleep(Duration::from_secs(1).saturating_sub(closed.elapsed()));
        let row = sample(session)?;
        self.observations.push(row.clone());
        self.residual.after_close(
            session,
            trace,
            baseline,
            closed + Duration::from_secs(5),
            row,
        )?;
        self.operations += 1;
        Ok(())
    }

    fn finish(
        mut self,
        session: &Mutex<Session>,
        trace: &Path,
        baseline: Lifetime,
        plan: &Plan<'_>,
    ) -> Result<Value> {
        let (now, end) = self.residual.after_close(
            session,
            trace,
            baseline,
            Instant::now() + Duration::from_secs(5),
            sample(session)?,
        )?;
        let attached = end.attached - baseline.attached;
        let requests = end.requests - baseline.requests;
        let exports = end.exports - baseline.exports;
        if matches!(plan.case, "L02" | "L03")
            && !plan.control
            && attached != i64::try_from(self.operations)?
        {
            return Err("Missing or duplicate subscription".into());
        }
        if plan.case == "L01" && (requests != 0 || exports != 0) {
            return Err("Unchanged settings triggered a refresh".into());
        }
        let memory = self
            .observations
            .iter()
            .map(|row| -> Result<f64> {
                Ok(row["anon_bytes"]
                    .as_u64()
                    .ok_or("missing anonymous memory")? as f64
                    / 1048576.0)
            })
            .collect::<Result<Vec<_>>>()?;
        let children = self
            .observations
            .iter()
            .map(descendants)
            .collect::<Result<Vec<_>>>()?;
        Ok(json!({
            "cycles_completed":self.operations,"samples_ms":self.samples,"duration_seconds":now["elapsed_seconds"],
            "resources":{"remaining_subscriptions":self.residual.live,"subscriptions":attached,
                "owned_workers_after_deadline":self.residual.workers,"requests":requests,"exports":exports},
            "app_after_each_close_mib":memory,"children_after_each_close":children,
            "after_each_close":self.observations,"immediate":self.working,"after_idle":now
        }))
    }
}

fn measure(d: &Desktop, plan: &Plan<'_>, trace: &Path, fixture: fixture::Fixture) -> Result<Value> {
    let session = Mutex::new(Session::new(d.app_pid()?)?);
    let first = sample(&session)?;
    let mut screen = Screen::attach(d, &fixture.key, Some(&session))?;
    screen.first_row()?;
    screen.wait("tracked publication", || {
        let published: Vec<Value> = serde_json::from_slice(&fs::read(&fixture.book)?)?;
        Ok(!published.is_empty())
    })?;
    thread::sleep(Duration::from_secs(1));
    screen.ready()?;
    let before = fixture::state(d, &fixture.book)?;
    let baseline = Lifetime::read(trace)?;
    let steady = sample(&session)?;
    if baseline.exports == 0 {
        return Err("Missing startup export trace".into());
    }
    let mut series = Series::default();
    let mut continuous = None;
    if plan.case == "T01" {
        let (done, rows) = soak::run(&screen, &session)?;
        series.operations = done;
        continuous = Some(rows);
    } else {
        for cycle in 0..plan.cycles {
            let start = Instant::now();
            let label = plan.exercise(&screen, cycle)?;
            series
                .samples
                .entry(label)
                .or_default()
                .push(start.elapsed().as_secs_f64() * 1000.0);
            series.record(&session, trace, baseline)?;
        }
        thread::sleep(plan.idle);
    }
    let mut result = series.finish(&session, trace, baseline, plan)?;
    result["correct"] = json!(fixture::state(d, &fixture.book)? == before);
    result["creation"] = fixture.creation;
    result["first"] = first;
    result["steady"] = steady;
    if let Some(trace) = continuous {
        result["soak_samples"] = Value::Array(trace);
    }
    Ok(result)
}

fn launch(d: &Desktop, plan: &Plan<'_>) -> Result<Value> {
    let fixture = fixture::create(d)?;
    if edits(plan.case).is_ok() {
        // Refresh the index invalidated by direct seeding before showing import preview.
        d.start(Some(&d.db), |d| {
            Screen::attach(d, &fixture.key, None)?.search()?;
            if read_db(&d.db)?
                .prepare("SELECT 1 FROM search_dirty")?
                .exists([])?
            {
                return Err("Fixture index is stale".into());
            }
            Ok(())
        })?;
    }
    let trace = d.home().join("trace");
    let path = trace.to_str().ok_or("invalid trace path")?;
    d.start_with_env(Some(&d.db), &[("SCRINIUM_PERF_TRACE", path)], |d| {
        measure(d, plan, &trace, fixture)
    })
}

/// Run the desktop measurement named by BINARY CASE [--cycles N] [--idle S] [--control].
pub fn run(args: &[String]) -> Result {
    let [binary, case, options @ ..] = args else {
        return Err("desktop BINARY CASE [--cycles N] [--idle S] [--control]".into());
    };
    if !matches!(case.as_str(), "L01" | "L02" | "L03" | "T01") {
        edits(case)?;
    }
    let mut plan = Plan {
        case,
        cycles: 4,
        idle: Duration::from_secs(1),
        control: false,
    };
    let mut args = options.iter();
    while let Some(option) = args.next() {
        match option.as_str() {
            "--cycles" => plan.cycles = args.next().ok_or("missing cycle count")?.parse()?,
            "--idle" => {
                plan.idle = Duration::from_secs(args.next().ok_or("missing idle seconds")?.parse()?)
            }
            "--control" => plan.control = true,
            _ => return Err(format!("Unknown desktop option {option}").into()),
        }
    }
    if plan.cycles == 0 {
        return Err("Expected a positive number of cycles".into());
    }
    let reports = tempfile::tempdir()?;
    let d = Desktop::measured(Path::new(binary), reports.path(), Duration::from_secs(25))?;
    d.scenario(case);
    let report = launch(&d, &plan);
    let finished = d.finish();
    let report = report?;
    finished?;
    println!("{report}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edit_diagnostics_preserve_standard_sequence() -> Result {
        assert_eq!(edits("M02")?, &[Edit::Authors, Edit::Import]);
        assert_eq!(edits("M02-editor")?, &[Edit::Authors]);
        assert_eq!(edits("M02-import")?, &[Edit::Import]);
        assert!(edits("other").is_err());
        Ok(())
    }

    #[test]
    fn retain_worst_residual_after_later_success() -> Result {
        let mut residual = Residual::default();
        residual.note(&json!({"descendants":2}), -3)?;
        residual.note(&json!({"descendants":0}), 0)?;
        assert_eq!(residual.workers, 2);
        assert_eq!(residual.live, 3);
        assert!(residual.note(&json!({}), 0).is_err());
        Ok(())
    }
}
