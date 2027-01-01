//! Build and run each isolated command under one suite deadline.
use crate::{
    error::Result,
    process::execute,
    scenarios::{marker, series, styles},
};
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    process::Command,
    time::{Duration, Instant},
};

const RUNTIME: &[&str] = &[
    "--manifest-path",
    "crates/reference-runtime/Cargo.toml",
    "--lib",
];
const STORAGE: &[&str] = &["-p", "reference-storage"];

fn runtime_filters(case: &str) -> Result<&'static [&'static str]> {
    match case {
        "Q03" => Ok(&["perf_q03_pdf_analysis"]),
        "Q04" => Ok(&["perf_q04_cache_boundaries"]),
        "S02" => Ok(&["idle_same_day_checks_latest_generation_once"]),
        "S03" => Ok(&[
            "perf_unresponsive_pdf_worker",
            "perf_large_pdf",
            "perf_stalled_viewport_discards_cancelled_jobs_without_losing_live_work",
            "queued_searches_collapse_in_place_without_losing_or_reordering_writes",
            "cancelled_extraction_does_not_start_a_decoder_or_publish_partial_pages",
        ]),
        _ => Err("no runtime tests for case".into()),
    }
}

fn test_command(group: &[&str], name: Option<&str>) -> Command {
    let mut command = Command::new("cargo");
    command
        .args(["nextest", "run", "--locked"])
        .args(group)
        .args(["--no-capture", "--no-tests", "fail"])
        .env("CARGO_TERM_COLOR", "never");
    if let Some(name) = name {
        command.args(["-E", &format!("test({name})")]);
    }
    command
}

pub(crate) struct Workloads {
    pub(crate) root: PathBuf,
    pub(crate) desktop: PathBuf,
    pub(crate) deadline: Instant,
}

impl Workloads {
    fn tests(&self, group: &[&str], names: &[&str]) -> Result<String> {
        if names.is_empty() {
            return execute(&mut test_command(group, None), self.deadline, true);
        }
        // Independent nextest invocations make an empty selector fail.
        let mut logs = String::new();
        for name in names {
            logs.push_str(&execute(
                &mut test_command(group, Some(name)),
                self.deadline,
                true,
            )?);
        }
        Ok(logs)
    }

    fn benchmark(&self, profiles: &[(usize, &str)]) -> Result<Value> {
        let mut timings = json!({});
        let mut measurements = json!({});
        for &(count, profile) in profiles {
            let mut command = Command::new(self.root.join("release/reference-cli"));
            command
                .args(["benchmark", "--rows", &count.to_string()])
                .env("SCRINIUM_PERF_JSON", "1");
            if profile != "standard" {
                command.arg(format!("--{profile}"));
            }
            let mut data = series(
                &execute(&mut command, self.deadline, false)?,
                count,
                profile,
            )?;
            let key = format!("{profile}.{count}");
            let samples = data
                .as_object_mut()
                .and_then(|d| d.remove("samples_ms"))
                .ok_or("missing samples")?;
            for (name, values) in samples.as_object().ok_or("invalid samples")? {
                timings[format!("{key}.{name}")] = values.clone();
            }
            measurements[key] = data;
        }
        Ok(json!({"samples_ms":timings,"measurements":measurements}))
    }

    fn desktop_command(&self, case: &str, cycles: usize, idle: usize) -> Result<Command> {
        let mut runner = Command::new(self.root.join("debug/desktop-qa"));
        let handler = match case {
            "M01-docx" | "M01-odt" => "word-screen",
            "Q02" => "library-screen",
            _ => "desktop",
        };
        runner
            .args(["perf", handler])
            .arg(self.desktop.join("debug/scrinium-bib"));
        match case {
            "M01-docx" | "M01-odt" => {
                runner.args([
                    "--pages",
                    "100",
                    "--cycles",
                    &cycles.to_string(),
                    "--saves",
                    "1",
                    "--idle",
                    &idle.to_string(),
                ]);
                if case == "M01-odt" {
                    runner.arg("--odt");
                }
            }
            "Q02" => {
                runner.args(["--rows", "100000", "--groups", "1", "--samples", "30"]);
            }
            "control" => {
                runner.args(["L03", "--cycles", "4", "--idle", "10", "--control"]);
            }
            "T01" => {
                if self.deadline.saturating_duration_since(Instant::now())
                    <= Duration::from_secs(7500)
                {
                    return Err("time_limit".into());
                }
                runner.arg(case);
            }
            _ => {
                runner.args([
                    case,
                    "--cycles",
                    &cycles.to_string(),
                    "--idle",
                    &idle.to_string(),
                ]);
            }
        }
        Ok(runner)
    }

    fn desktop_case(&self, case: &str, cycles: usize, idle: usize) -> Result<Value> {
        let mut runner = self.desktop_command(case, cycles, idle)?;
        let output = execute(&mut runner, self.deadline, false)?;
        let mut data: Value = serde_json::from_str(
            output
                .trim()
                .lines()
                .last()
                .ok_or("missing desktop result")?,
        )?;
        if let Some(format) = case.strip_prefix("M01-") {
            if data["format"] != format
                || data["pages"] != 100
                || data["idle_after_close_s"].as_f64() != Some(idle as f64)
            {
                return Err("incorrect preview fixture".into());
            }
            data["cycles_completed"] = json!(
                data["app_after_each_close_mib"]
                    .as_array()
                    .ok_or("missing memory")?
                    .len()
            );
        }
        if case == "Q02" {
            if !data["samples_ms"].is_object() {
                return Err("invalid library samples".into());
            }
            let output = self.tests(
                &[STORAGE, &["--lib"]].concat(),
                &["viewport_scroll_reuses_batched_queries"],
            )?;
            data["counters"] = marker(&output, case)?;
            data["samples_ms"]["db_rows_150_50_50"] = json!([data["counters"]["db_ms"]]);
        }
        Ok(data)
    }

    fn allocation(&self) -> Result<Value> {
        let directory = tempfile::tempdir()?;
        let probe = directory.path().join("profile.so");
        let compile = &mut Command::new("cc");
        compile
            .args([
                "-std=c11",
                "-Wall",
                "-Wextra",
                "-Werror",
                "-O2",
                "-fPIC",
                "-shared",
                "tests/performance/allocation.c",
                "-o",
            ])
            .arg(&probe)
            .arg("-ldl");
        execute(compile, self.deadline, false)?;
        let mut command = Command::new(self.root.join("release/reference-cli"));
        command
            .args(["benchmark", "--rows", "1000"])
            .env("LD_PRELOAD", probe);
        Ok(json!({"allocation":marker(&execute(&mut command,self.deadline,true)?,"A01")?}))
    }
    pub(crate) fn measure(&self, case: &str, cycles: usize, idle: usize) -> Result<Value> {
        match case {
            "Q01" => {
                let mut data = self.benchmark(&[
                    (1000, "standard"),
                    (10000, "standard"),
                    (100000, "standard"),
                ])?;
                let command =
                    &mut Command::new(self.desktop.join("debug/examples/citation_performance"));
                let styles = styles(&execute(command, self.deadline, false)?)?;
                for (key, value) in styles.as_object().ok_or("invalid styles")? {
                    data["samples_ms"][format!("styles.{key}")] = json!([value["total_ms"]]);
                }
                data["styles"] = styles;
                Ok(data)
            }
            "Q03" | "Q04" => {
                Ok(json!({"counters":marker(&self.tests(RUNTIME,runtime_filters(case)?)?,case)?}))
            }
            "S01" => {
                let transfer = [STORAGE, &["--test", "transfer"]].concat();
                self.tests(
                    &transfer,
                    &[
                        "interrupted_import_recovers_only_committed_lines",
                        "endnote_import_accepts_tag_and_collection_writes_between_durable_rows",
                        "cancelled_import_resumes_without_duplicating_keys_or_losing_private_edits",
                    ],
                )?;
                let attachment_tests = [
                    "cleanup_after_commit_keeps_failed_jobs_and_retries",
                    "reviewed_replacement_keeps_the_exact_edited_copy_and_can_export_without_overwriting",
                ];
                self.tests(
                    &[STORAGE, &["--test", "attachments"]].concat(),
                    &attachment_tests,
                )?;
                let output = self.tests(
                    &[&transfer[..], &["--run-ignored", "only"]].concat(),
                    &["perf_resume_large_import"],
                )?;
                let counters = marker(&output, case)?;
                Ok(
                    json!({"checks":6,"counters":counters,"samples_ms":{"recovery":[counters["resume_ms"]]}}),
                )
            }
            "S02" => {
                self.tests(&[STORAGE, &["--test", "backup"]].concat(), &[])?;
                Ok(json!({"counters":marker(&self.tests(RUNTIME,runtime_filters(case)?)?,case)?}))
            }
            "S03" => {
                self.tests(RUNTIME, runtime_filters(case)?)?;
                self.benchmark(&[(100000, "rich"), (100000, "skew")])
            }
            "A01" => self.allocation(),
            "L01" | "L02" | "L03" | "M01-docx" | "M01-odt" | "M02" | "T01" | "Q02" | "control" => {
                self.desktop_case(case, cycles, idle)
            }
            _ => Err("unknown case".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_graphical_cases_use_the_prepared_rust_driver() -> Result<()> {
        let workloads = Workloads {
            root: PathBuf::from("workspace"),
            desktop: PathBuf::from("app"),
            deadline: Instant::now() + Duration::from_secs(7600),
        };
        for (case, handler, flag) in [
            ("Q02", "library-screen", "--samples"),
            ("M01-docx", "word-screen", "--pages"),
            ("M01-odt", "word-screen", "--odt"),
            ("control", "desktop", "--control"),
            ("M02", "desktop", "--cycles"),
            ("T01", "desktop", "T01"),
        ] {
            let command = workloads.desktop_command(case, 16, 60)?;
            assert_eq!(
                command.get_program(),
                workloads.root.join("debug/desktop-qa").as_os_str()
            );
            let args = command.get_args().collect::<Vec<_>>();
            assert_eq!(args[0], "perf");
            assert_eq!(args[1], handler);
            assert_eq!(
                args[2],
                workloads.desktop.join("debug/scrinium-bib").as_os_str()
            );
            assert!(args.iter().any(|item| *item == flag));
        }
        Ok(())
    }

    #[test]
    fn every_runtime_case_requires_each_selector_against_the_warmed_manifest() -> Result<()> {
        for (case, count) in [("Q03", 1), ("Q04", 1), ("S02", 1), ("S03", 5)] {
            let filters = runtime_filters(case)?;
            assert_eq!(filters.len(), count);
            for name in filters {
                let command = test_command(RUNTIME, Some(name));
                let args = command
                    .get_args()
                    .map(|s| s.to_string_lossy())
                    .collect::<Vec<_>>();
                for expected in [
                    "--locked",
                    "--lib",
                    "crates/reference-runtime/Cargo.toml",
                    "--no-tests",
                    "fail",
                    "-E",
                ] {
                    assert!(args.iter().any(|arg| arg == expected));
                }
                assert!(args.iter().any(|arg| arg == &format!("test({name})")));
            }
        }
        assert!(runtime_filters("empty").is_err());
        Ok(())
    }
}
