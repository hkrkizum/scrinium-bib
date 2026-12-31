//! Offline E5-small inference inside a disposable copy of the desktop executable.
use super::model::{Model, digest, unit};
use candle_core::{DType, Device, Tensor};
use candle_nn::VarBuilder;
use candle_transformers::models::bert::{BertModel, Config};
use serde::Deserialize;
use serde_json::json;
use std::{
    fs::File,
    io::{self, BufRead, Read, Write},
    path::Path,
};
use tokenizers::{Tokenizer, TruncationParams};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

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

struct Small {
    tokenizer: Tokenizer,
    bert: BertModel,
}

impl Small {
    fn load(model: &Model) -> Result<Self> {
        model.validate()?;
        if !model.candle {
            return Err("Candle profile required".into());
        }
        let mut tokenizer = Tokenizer::from_bytes(verified(
            &model.tokenizer,
            &model.tokenizer_sha256,
            32 << 20,
        )?)?;
        tokenizer.with_padding(None);
        tokenizer.with_truncation(Some(TruncationParams {
            max_length: model.max_length,
            ..Default::default()
        }))?;
        // This preset has fixed dimensions. Never deserialize a user-supplied graph.
        let config = Config {
            vocab_size: 250037,
            hidden_size: 384,
            intermediate_size: 1536,
            ..Config::default()
        };
        let weights = verified(&model.model, &model.model_sha256, 512 << 20)?;
        let vb = VarBuilder::from_buffered_safetensors(weights, DType::F32, &Device::Cpu)?;
        let bert = BertModel::load(vb, &config)?;
        Ok(Self { tokenizer, bert })
    }

    fn encode(&self, text: &str) -> Result<Vec<f32>> {
        if text.trim().is_empty() {
            return Err("Missing input".into());
        }
        let encoding = self.tokenizer.encode(text, true)?;
        let ids = Tensor::new(encoding.get_ids(), &Device::Cpu)?.unsqueeze(0)?;
        let mask = Tensor::new(encoding.get_attention_mask(), &Device::Cpu)?.unsqueeze(0)?;
        // Unpadded single sequences keep the result independent of batch composition.
        let hidden = self.bert.forward(&ids, &ids.zeros_like()?, Some(&mask))?;
        let row = hidden.squeeze(0)?.mean(0)?;
        let vector = row
            .broadcast_div(&row.sqr()?.sum_all()?.sqrt()?)?
            .to_vec1::<f32>()?;
        if !unit(&vector, 384) {
            return Err("Invalid embedding".into());
        }
        Ok(vector)
    }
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

pub(super) fn serve(mut input: impl BufRead, out: &mut impl Write) -> Result<()> {
    let profile: Model = serde_json::from_slice(&frame(&mut input, 65536)?.ok_or("No profile")?)?;
    let model = Small::load(&profile)?;
    model.encode("test")?;
    writeln!(
        out,
        "{}",
        json!({"ready":true,"backend":"candle","peak_mib":peak_mib()})
    )?;
    out.flush()?;
    while let Some(line) = frame(&mut input, 32 << 20)? {
        let batch: Batch = serde_json::from_slice(&line)?;
        if batch.texts.is_empty() || batch.texts.len() > profile.batch {
            return Err("Invalid batch".into());
        }
        let rows = batch
            .texts
            .iter()
            .map(|s| model.encode(s))
            .collect::<Result<Vec<_>>>()?;
        writeln!(out, "{}", json!({"vectors":rows}))?;
        out.flush()?;
    }
    Ok(())
}

pub(crate) fn run() {
    let mut out = io::stdout().lock();
    if serve(io::stdin().lock(), &mut out).is_err() {
        // A closed pipe means the parent cancelled. Never echo paths or user text.
        let _ = writeln!(
            out,
            "{}",
            json!({"error":"Candle E5 failed. Check the official weights, tokenizer, memory and input size."})
        );
    }
}
