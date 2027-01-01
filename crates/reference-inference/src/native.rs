//! Bounded protocol for the two pinned Rust engines. Never load an arbitrary graph.
use super::error::NativeResult as Result;
use super::{
    candle,
    model::{Model, digest},
    rten,
};
use serde::Deserialize;
use serde_json::json;
use std::{
    fs::File,
    io::{self, BufRead, Read, Write},
    path::Path,
};
use tokenizers::{Tokenizer, TruncationParams};

fn verified(path: &Path, hash: &str, limit: u64) -> Result<Vec<u8>> {
    let file = File::open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.len() > limit {
        return Err("Unexpected model file".into());
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(limit + 1).read_to_end(&mut bytes)?;
    if digest(&bytes) != hash {
        return Err("File SHA-256 mismatch".into());
    }
    Ok(bytes)
}

fn peak_mib() -> Option<u64> {
    std::fs::read_to_string("/proc/self/status")
        .ok()?
        .lines()
        .find_map(|s| s.strip_prefix("VmHWM:"))?
        .split_whitespace()
        .next()?
        .parse::<u64>()
        .ok()
        .map(|kb| kb.div_ceil(1024))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Batch {
    texts: Vec<String>,
}

fn frame(input: &mut impl BufRead, limit: u64) -> Result<Option<Vec<u8>>> {
    let mut line = Vec::new();
    if input.take(limit).read_until(b'\n', &mut line)? == 0 {
        return Ok(None);
    }
    if !line.ends_with(b"\n") {
        return Err("Incomplete frame".into());
    }
    Ok(Some(line))
}

/// Read a profile followed by batches from a bounded JSON-lines stream.
/// Verify the native preset and the bytes of both files before loading weights.
pub fn serve(expected: &str, mut input: impl BufRead, out: &mut impl Write) -> Result<()> {
    let profile: Model = serde_json::from_slice(&frame(&mut input, 65536)?.ok_or("No profile")?)?;
    profile.validate()?;
    if expected != profile.backend() || !(profile.candle || profile.rten) {
        return Err("Invalid native preset".into());
    }
    let mut tokenizer = Tokenizer::from_bytes(verified(
        &profile.tokenizer,
        &profile.tokenizer_sha256,
        32 << 20,
    )?)?;
    tokenizer.with_padding(None);
    tokenizer.with_truncation(Some(TruncationParams {
        max_length: profile.max_length,
        ..Default::default()
    }))?;
    let limit = if profile.rten { 128 << 20 } else { 512 << 20 };
    let weights = verified(&profile.model, &profile.model_sha256, limit)?;
    type Encode = Box<dyn Fn(&[String]) -> Result<Vec<Vec<f32>>>>;
    let encode: Encode = if profile.rten {
        let model = rten::Small::load(tokenizer, weights)?;
        Box::new(move |texts| model.encode(texts))
    } else {
        let model = candle::Small::load(tokenizer, weights)?;
        Box::new(move |texts| model.encode(texts, profile.batch))
    };
    encode(&["test".into()])?;
    writeln!(
        out,
        "{}",
        json!({"ready":true,"backend":expected,"peak_mib":peak_mib()})
    )?;
    out.flush()?;
    while let Some(line) = frame(&mut input, 32 << 20)? {
        let batch: Batch = serde_json::from_slice(&line)?;
        if batch.texts.is_empty() || batch.texts.len() > profile.request_limit() {
            return Err("Invalid batch".into());
        }
        let rows = encode(&batch.texts)?;
        writeln!(out, "{}", json!({"vectors":rows}))?;
        out.flush()?;
    }
    Ok(())
}

/// Serve a native worker on standard I/O without reporting local paths or text.
pub fn run(expected: &str) {
    let mut out = io::stdout().lock();
    if serve(expected, io::stdin().lock(), &mut out).is_err() {
        // A closed pipe means the parent cancelled. Never echo paths or user text.
        let _ = writeln!(
            out,
            "{}",
            json!({"error":"Native E5 inference failed. Check the official weights, tokenizer, memory and input size."})
        );
    }
}
