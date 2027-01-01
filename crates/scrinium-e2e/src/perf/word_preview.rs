//! Measure the stream page worker independently of the UI and citation formatting.
use crate::{
    documents::manuscripts,
    environment::{Owned, Profile, Result},
};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    path::Path,
    process::Stdio,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

fn draft(count: usize, is_odt: bool) -> Result<Vec<u8>> {
    let mut extra = String::new();
    for page in 1..=count {
        if page > 1 {
            if is_odt {
                extra.push_str(&format!(
                    r#"<text:p text:style-name="Next">Section {page}</text:p>"#
                ));
            } else {
                extra.push_str(&format!("<w:p><w:pPr><w:pageBreakBefore/></w:pPr><w:r><w:t>Section {page}</w:t></w:r></w:p>"));
            }
        }
        for paragraph in 1..=6 {
            let line = format!(
                "Example paragraph {page}.{paragraph}. Repeat the experiment at different scales. &#21407;&#31295;&#12398;&#30906;&#35469; ({page})."
            );
            if is_odt {
                extra.push_str(&format!("<text:p>{line}</text:p>"));
            } else {
                extra.push_str(&format!("<w:p><w:r><w:t>{line}</w:t></w:r></w:p>"));
            }
        }
    }
    if is_odt {
        manuscripts::odt("Alpha", &extra, None)
    } else {
        manuscripts::draft("Alpha", &extra)
    }
}

fn memory_fields(status: &str) -> Result<Value> {
    let mut result = json!({"worker_peak_mib":null,"worker_rss_mib":null,"worker_anon_mib":null});
    for line in status.lines() {
        let mut fields = line.split_whitespace();
        let name = match fields.next() {
            Some("VmHWM:") => "worker_peak_mib",
            Some("VmRSS:") => "worker_rss_mib",
            Some("RssAnon:") => "worker_anon_mib",
            _ => continue,
        };
        let kib = fields
            .next()
            .ok_or("missing memory counter")?
            .parse::<u64>()?;
        result[name] = json!((kib as f64 * 100.0 / 1024.0).round_ties_even() / 100.0);
    }
    Ok(result)
}

/// Read peak, current and anonymous resident memory in MiB. Preserve unavailable values as null.
pub fn memory(pid: u32) -> Result<Value> {
    // Procfs can disappear between the process observation and the memory sample.
    let text = fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
    memory_fields(&text)
}

fn word(stream: &mut impl Read) -> Result<u32> {
    let mut bytes = [0; 4];
    stream.read_exact(&mut bytes)?;
    Ok(u32::from_le_bytes(bytes))
}

fn atlas(stream: &mut impl Read) -> Result<(u32, u32)> {
    let size = word(stream)?;
    if !(4..=32 * 1024 * 1024).contains(&size) {
        return Err("Invalid map length".into());
    }
    let mut bytes = vec![0; usize::try_from(size)?];
    stream.read_exact(&mut bytes)?;
    let count = word(&mut bytes.as_slice())?;
    if count < 2 {
        return Err("Insufficient pages for turn timing".into());
    }
    Ok((count, size))
}

fn raster(stream: &mut impl Read, count: u32) -> Result {
    let total = word(stream)?;
    let width = word(stream)?;
    let height = word(stream)?;
    let _points = word(stream)?;
    if total != count || !(1..=3072).contains(&width) || !(1..=3072).contains(&height) {
        return Err("Mismatched page metadata".into());
    }
    let mut bytes = vec![0; usize::try_from(width * height * 4)?];
    stream.read_exact(&mut bytes)?;
    Ok(())
}

fn exchange(
    input: &mut impl Write,
    output: &mut impl Read,
    source: &[u8],
    compact: bool,
    start: Instant,
) -> Result<Value> {
    input.write_all(&u32::try_from(source.len())?.to_le_bytes())?;
    input.write_all(source)?;
    input.flush()?;
    let (count, size) = atlas(output)?;
    let layout = start.elapsed().as_secs_f64();
    let mut samples = [0.0; 5];
    for (sample, index) in samples.iter_mut().zip([0, 1, count - 1, count / 2, 0]) {
        let before = Instant::now();
        input.write_all(&(index | (u32::from(compact) << 31)).to_le_bytes())?;
        input.flush()?;
        raster(output, count)?;
        *sample = before.elapsed().as_secs_f64();
    }
    samples[1..].sort_by(f64::total_cmp);
    let millis = |s: f64| (s * 10000.0).round_ties_even() / 10.0;
    Ok(json!({
        "pages":count,"compact":compact,"map_bytes":size,"layout_map_ms":millis(layout),
        "first_page_ms":millis(layout+samples[0]),"page_turn_median_ms":millis((samples[2]+samples[3])/2.0)
    }))
}

fn measure(binary: &Path, source: Vec<u8>, compact: bool) -> Result<Value> {
    let profile = Profile::new()?;
    let mut command = profile.command(binary);
    command
        .args(["--docx-page-worker", "stream"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    let start = Instant::now();
    let mut worker = Owned::spawn(&mut command)?;
    let mut input = worker.take_stdin()?;
    let mut output = worker.take_stdout()?;
    // Bound the whole exchange, including a worker that never sends its first frame.
    let (send, receive) = mpsc::sync_channel(1);
    let task = thread::spawn(move || {
        let answer =
            exchange(&mut input, &mut output, &source, compact, start).map_err(|e| e.to_string());
        // On timeout the owner tears down the process group and closes the receiver.
        let _ = send.send((answer, input));
    });
    let (answer, input) = receive.recv_timeout(Duration::from_secs(240))?;
    task.join().map_err(|_| "page worker I/O thread failed")?;
    let mut result = answer?;
    let counters = memory(worker.pid())?;
    for name in ["worker_peak_mib", "worker_rss_mib", "worker_anon_mib"] {
        result[name] = counters[name].clone();
    }
    drop(input);
    worker.close(Duration::from_secs(5))?;
    Ok(result)
}

/// Measure 10 and 100 pages using the original preview command-line options.
pub fn run(args: &[String]) -> Result {
    let (binary, options) = args
        .split_first()
        .ok_or("word-preview BINARY [--odt] [--full-resolution]")?;
    let binary = Path::new(binary).canonicalize()?;
    let mut compact = true;
    let mut is_odt = false;
    for option in options {
        match option.as_str() {
            "--odt" => is_odt = true,
            "--full-resolution" => compact = false,
            _ => return Err(format!("Unknown word-preview option {option}").into()),
        }
    }
    for count in [10, 100] {
        let mut report = measure(&binary, draft(count, is_odt)?, compact)?;
        if report["pages"] != count {
            return Err("Fixture overflowed requested page count".into());
        }
        report["format"] = json!(if is_odt { "odt" } else { "docx" });
        println!("{report}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_oversize_atlas_and_truncated_or_mismatched_pages() -> Result {
        for n in [0_u32, 3, 32 * 1024 * 1024 + 1] {
            assert!(atlas(&mut n.to_le_bytes().as_slice()).is_err());
        }
        let mut frame = vec![];
        for n in [2_u32, 1, 1, 0, 255] {
            frame.extend(n.to_le_bytes());
        }
        assert!(raster(&mut frame.as_slice(), 2).is_ok());
        assert!(raster(&mut &frame[..19], 2).is_err());
        assert!(raster(&mut frame.as_slice(), 1).is_err());
        frame[4..8].copy_from_slice(&3073_u32.to_le_bytes());
        assert!(raster(&mut frame.as_slice(), 2).is_err());
        Ok(())
    }

    #[test]
    fn ordering_and_compact_flag_are_part_of_the_workload() -> Result {
        let mut worker = vec![];
        for word in [4_u32, 10] {
            worker.extend(word.to_le_bytes());
        }
        for _ in 0..5 {
            for word in [10_u32, 1, 1, 0, 1] {
                worker.extend(word.to_le_bytes());
            }
        }
        let mut input = vec![];
        let result = exchange(
            &mut input,
            &mut worker.as_slice(),
            b"x",
            true,
            Instant::now(),
        )?;
        assert_eq!(result["pages"], 10);
        assert_eq!(result["map_bytes"], 4);
        let requests: Vec<_> = input[5..]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|x| u32::from_le_bytes(*x))
            .collect();
        assert_eq!(requests, [0, 1, 9, 5, 0].map(|v| v | (1 << 31)));
        Ok(())
    }

    #[test]
    fn missing_counters_remain_null() -> Result {
        let data = memory_fields("VmHWM: 2048 kB\nRssAnon: 1536 kB\n")?;
        assert_eq!(data["worker_peak_mib"], 2.0);
        assert_eq!(data["worker_anon_mib"], 1.5);
        assert!(data["worker_rss_mib"].is_null());
        assert!(memory_fields("RssAnon: bad kB").is_err());
        Ok(())
    }
}
