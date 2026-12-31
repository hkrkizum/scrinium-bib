//! Standalone E5-small comparison. No dynamic plugin or fallback to another backend.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::{self, BufRead, Read, Write};
use tokenizers::{Tokenizer, TruncationParams};

#[cfg(any(feature = "flex", feature = "gpu"))]
mod bert;
#[cfg(feature = "rten")]
mod rt;
#[cfg(any(feature = "ort-static", feature = "ort-dynamic"))]
mod static_ort;
#[cfg(feature = "tract")]
mod tract;

mod input;
use crate::input::{Forward, Input, Result};

const FP: &str = "ca456c06b3a9505ddfd9131408916dd79290368331e7d76bb621f1cba6bc8665";
const INT: &str = "dd476dd0c2514e9b9be83aeb3853fac0763e0bdf4a71645407587d77c48a2d88";
const SAFE: &str = "1a55775f53449dac10a2bcbc312469fac40b96d53198c407081a831f81c98477";
const TOK: &str = "0b44a9d7b51c3c62626640cda0e2c2f70fdacdc25bbbd68038369d14ebdf4c39";

fn verified(path: &Value, expected: &str, limit: u64) -> Result<Vec<u8>> {
    let file = std::fs::File::open(path.as_str().ok_or("Missing path")?)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.len() > limit {
        return Err("File size".into());
    }
    let mut data = Vec::with_capacity(meta.len() as usize);
    file.take(limit + 1).read_to_end(&mut data)?;
    let mut digest = String::new();
    for byte in Sha256::digest(&data) {
        use std::fmt::Write;
        write!(digest, "{byte:02x}")?;
    }
    if digest != expected {
        return Err("Unexpected model revision".into());
    }
    Ok(data)
}

fn load(name: &str, bytes: Vec<u8>, threads: usize) -> Result<Forward> {
    match (name, bytes, threads) {
        #[cfg(feature = "rten")]
        ("rten", data, _) => rt::load(data),
        #[cfg(feature = "tract")]
        ("tract", data, _) => tract::load(data),
        #[cfg(feature = "ort-dynamic")]
        ("ort-dynamic", data, n) => static_ort::load(data, n),
        #[cfg(all(feature = "ort-static", not(feature = "ort-dynamic")))]
        ("ort", data, n) => static_ort::load(data, n),
        #[cfg(feature = "flex")]
        ("flex", data, _) => bert::load(data, burn::tensor::Device::flex()),
        #[cfg(feature = "gpu")]
        ("gpu", data, _) => bert::gpu(data),
        _ => Err("Backend unavailable in this build".into()),
    }
}

fn configured_tokenizer(path: &Value) -> Result<Tokenizer> {
    let mut tokenizer = Tokenizer::from_bytes(verified(path, TOK, 32 << 20)?)?;
    tokenizer.with_padding(None);
    tokenizer.with_truncation(Some(TruncationParams {
        max_length: 512,
        ..Default::default()
    }))?;
    Ok(tokenizer)
}

fn main() -> Result<()> {
    if cfg!(all(feature = "ort-dynamic", feature = "ort-static")) {
        return Err("Build exactly one native ORT mode".into());
    }
    let name = std::env::var("SCRINIUM_PROBE")?;
    let mut stdin = io::stdin().lock();
    let mut stdout = io::stdout().lock();
    let mut frame = String::new();
    stdin.by_ref().take(65536).read_line(&mut frame)?;
    let config: Value = serde_json::from_str(&frame)?;
    let batch = config["batch"].as_u64().ok_or("Missing batch")? as usize;
    let threads = config["threads"].as_u64().ok_or("Missing threads")? as usize;
    let hash = match (config["precision"].as_str(), name.as_str()) {
        (Some("fp32"), "flex" | "gpu") => SAFE,
        (Some("fp32"), _) => FP,
        (Some("int8"), "ort" | "ort-dynamic" | "rten" | "tract") if batch == 1 => INT,
        _ => return Err("Unsupported precision or dynamic INT8 batch".into()),
    };
    if !(1..=64).contains(&batch)
        || !(1..=64).contains(&threads)
        || config["model_sha256"] != hash
        || config["tokenizer_sha256"] != TOK
    {
        return Err("Invalid profile".into());
    }
    let tokenizer = configured_tokenizer(&config["tokenizer"])?;
    let mut forward = load(&name, verified(&config["model"], hash, 512 << 20)?, threads)?;
    let mut encode = |texts: &[String]| -> Result<Vec<Vec<f32>>> {
        if texts.len() > batch || texts.iter().any(|s| s.trim().is_empty()) {
            return Err("Invalid frame".into());
        }
        let tokens = texts
            .iter()
            .map(|t| tokenizer.encode(t.as_str(), true))
            .collect::<Result<Vec<_>>>()?;
        let input = Input::new(&tokens.iter().map(|t| t.get_ids()).collect::<Vec<_>>())?;
        input.pool(&forward(&input)?)
    };
    encode(&["test".into()])?;
    writeln!(stdout, "{}", json!({"ready":true,"backend":name}))?;
    stdout.flush()?;
    loop {
        frame.clear();
        if stdin.by_ref().take(32 << 20).read_line(&mut frame)? == 0 {
            break;
        }
        if !frame.ends_with('\n') {
            return Err("Truncated message".into());
        }
        #[derive(serde::Deserialize)]
        struct Request {
            texts: Vec<String>,
        }
        let req: Request = serde_json::from_str(&frame)?;
        let vectors = encode(&req.texts)?;
        writeln!(stdout, "{}", json!({"vectors":vectors}))?;
        stdout.flush()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires local OA150 texts and Python tokenizer fixture"]
    fn matches_all_python_ids() -> Result<()> {
        let path = std::env::var("E5_DIR")?;
        let tokenizer = configured_tokenizer(&json!(format!("{path}/tokenizer.json")))?;
        let samples = std::fs::File::open(std::env::var("TOKEN_FIXTURE")?)?;
        let mut rows = 0;
        let mut tokens = 0;
        for line in io::BufReader::new(samples).lines() {
            let (text, ids): (String, Vec<u32>) = serde_json::from_str(&line?)?;
            let encoded = tokenizer.encode(text, true)?;
            rows += 1;
            tokens += ids.len();
            if encoded.get_ids() != ids || !(1..=512).contains(&ids.len()) {
                return Err(format!("Mismatch at row {rows}").into());
            }
        }
        assert_eq!(rows, 150 + 36 + 21442);
        println!("Matched {rows} rows and {tokens} tokens");
        Ok(())
    }

    #[test]
    fn masked_pool_checks_shape_and_padding() -> Result<()> {
        let batch = Input::new(&[&[1, 2], &[3]])?;
        assert_eq!(batch.ids, [1, 2, 3, 1]);
        assert_eq!(batch.mask, [1, 1, 1, 0]);
        assert!(batch.pool(&[]).is_err());
        let mut data = vec![0.; 4 * 384];
        data[1] = 1.;
        data[384 + 1] = 2.;
        data[768 + 2] = 1.;
        data[1152 + 3] = 4.;
        let rows = batch.pool(&data)?;
        assert_eq!(rows[0][1], 1.);
        assert_eq!(rows[1][2], 1.);
        data[1] = f32::NAN;
        assert!(batch.pool(&data).is_err());
        assert!(Input::new(&[&[]]).is_err());
        Ok(())
    }
}
