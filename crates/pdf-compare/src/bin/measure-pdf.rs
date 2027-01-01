//! One Linux probe child per process, or a summary of recorded observations.
use pdf_compare::Result;
use serde_json::{Value, json};
use std::{env, fs};

fn median(mut values: Vec<u64>, scale: f64, precision: usize) -> Result<f64> {
    if values.is_empty() {
        return Err("Missing observations".into());
    }
    values.sort_unstable();
    let n = values.len();
    let center = f64::midpoint(values[(n - 1) / 2] as f64, values[n / 2] as f64);
    // Decimal rounding on the binary float, including ties to even.
    Ok(format!("{:.*}", precision, center / scale).parse()?)
}

fn number(value: &Value) -> Result<u64> {
    value
        .as_u64()
        .ok_or_else(|| "Expected a nonnegative integer".into())
}

fn summarize(runs: &[Value]) -> Result<Value> {
    let mut opening = vec![];
    let mut first = vec![];
    let mut combined = vec![];
    let mut warm = vec![];
    let mut text = vec![];
    let mut rss = vec![];
    for run in runs {
        let open = number(&run["open_us"])?;
        let [initial, next @ ..] = run["render_us"]
            .as_array()
            .ok_or("Missing renders")?
            .as_slice()
        else {
            return Err("Missing first render".into());
        };
        if next.is_empty() {
            return Err("Missing warm renders".into());
        }
        let initial = number(initial)?;
        opening.push(open);
        first.push(initial);
        combined.push(open.checked_add(initial).ok_or("First render overflow")?);
        for time in next {
            warm.push(number(time)?);
        }
        text.push(number(&run["text_us"])?);
        rss.push(number(&run["rss_kib"])?);
    }
    Ok(json!({
        "open_ms": median(opening, 1000.0, 3)?,
        "first_ms": median(first, 1000.0, 3)?,
        "open_first_ms": median(combined, 1000.0, 3)?,
        "warm_ms": median(warm, 1000.0, 3)?,
        "text_ms": median(text, 1000.0, 3)?,
        "peak_mib": median(rss, 1024.0, 2)?
    }))
}

#[cfg(target_os = "linux")]
fn sample(binary: &str, source: &str, width: &str, output: &str) -> Result<Value> {
    use nix::sys::resource::{UsageWho, getrusage};
    use std::process::{Command, Stdio};
    // Linux reports the largest waited-for child. Each invocation of this
    // executable waits for exactly one child, so this is that probe's peak.
    let result = Command::new(binary)
        .args([source, width, "5", output])
        .stderr(Stdio::inherit())
        .output()?;
    if !result.status.success() {
        return Err(format!("Probe {binary} failed: {}", result.status).into());
    }
    let rss = getrusage(UsageWho::RUSAGE_CHILDREN)?.max_rss();
    let mut report: Value = serde_json::from_slice(&result.stdout)?;
    if number(&report["width"])? != width.parse::<u64>()?
        || report["render_us"].as_array().is_none_or(|r| r.len() != 5)
        || rss <= 0
    {
        return Err("Incomplete probe result".into());
    }
    report["rss_kib"] = json!(rss);
    Ok(report)
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let row = match args.as_slice() {
        #[cfg(target_os = "linux")]
        [command, engine, pdf, width, output] if command == "sample" => {
            sample(engine, pdf, width, output)?
        }
        [command, file, engine] if command == "summary" => {
            let runs: Value = serde_json::from_slice(&fs::read(file)?)?;
            let samples = runs[engine].as_array().ok_or("Missing engine")?;
            if samples.len() != 6 {
                return Err("Expected exactly six runs".into());
            }
            summarize(samples)?
        }
        _ => {
            return Err(
                "Expected sample BINARY PDF WIDTH OUTPUT (Linux) or summary RUNS ENGINE".into(),
            );
        }
    };
    println!("{row}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn trial(open: u64, first: u64) -> Value {
        json!({"open_us":open,"render_us":[first,500,1500],"rss_kib":2048,"text_us":100})
    }

    #[test]
    fn opening_and_first_render_are_paired_before_the_median() -> Result<()> {
        let runs = [trial(2000, 1000), trial(4000, 5000), trial(500, 8000)];
        assert_eq!(
            summarize(&runs)?,
            json!({
                "open_ms":2.0, "first_ms":5.0, "open_first_ms":8.5,
                "warm_ms":1.0, "peak_mib":2.0, "text_ms":0.1
            })
        );
        Ok(())
    }

    #[test]
    fn incomplete_samples_cannot_count_as_warm_renders() {
        let mut run = trial(1, 42);
        run["render_us"] = json!([42]);
        assert!(summarize(&[run]).is_err());
        assert!(summarize(&[]).is_err());
        assert!(summarize(&[json!({})]).is_err());
    }

    #[test]
    fn round_the_even_median_once_in_the_requested_units() -> Result<()> {
        let mut one = trial(3, 600);
        one["rss_kib"] = json!(1152);
        let mut two = trial(4, 800);
        two["rss_kib"] = json!(1152);
        let row = summarize(&[one, two])?;
        assert_eq!(row["open_ms"], 0.004);
        assert_eq!(row["peak_mib"], 1.12);
        Ok(())
    }
}
