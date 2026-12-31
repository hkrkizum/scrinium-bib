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

    fn encode(&self, texts: &[String], cap: usize) -> Result<Vec<Vec<f32>>> {
        if texts.is_empty() || texts.iter().any(|s| s.trim().is_empty()) {
            return Err("Missing input".into());
        }
        let encodings = texts
            .iter()
            .map(|s| self.tokenizer.encode(s.as_str(), true))
            .collect::<Result<Vec<_>>>()?;
        let lengths = encodings.iter().map(|e| e.len()).collect::<Vec<_>>();
        let pad = self
            .tokenizer
            .token_to_id("<pad>")
            .ok_or("Missing pad token")?;
        let mut output = vec![Vec::new(); texts.len()];
        for group in groups(&lengths, cap)? {
            let width = lengths[group[0]];
            let shape = (group.len(), width);
            let mut ids = vec![pad; shape.0 * width];
            let mut mask = vec![0u32; ids.len()];
            for (j, &i) in group.iter().enumerate() {
                let span = j * width..j * width + lengths[i];
                ids[span.clone()].copy_from_slice(encodings[i].get_ids());
                mask[span].fill(1);
            }
            let ids = Tensor::from_vec(ids, shape, &Device::Cpu)?;
            let mask = Tensor::from_vec(mask, shape, &Device::Cpu)?;
            let hidden = self.bert.forward(&ids, &ids.zeros_like()?, Some(&mask))?;
            let rows = pool(&hidden, &mask)?;
            if rows.len() != group.len() {
                return Err("Unexpected row count".into());
            }
            for (i, row) in group.into_iter().zip(rows) {
                output[i] = row;
            }
        }
        if output.iter().any(|v| !unit(v, 384)) {
            return Err("Invalid embedding".into());
        }
        Ok(output)
    }
}

// Process long sequences first. Bound both intermediate and attention tensors.
// Split out short tails rather than padding them to more than twice their length.
fn groups(lengths: &[usize], cap: usize) -> Result<Vec<Vec<usize>>> {
    if cap == 0 || lengths.iter().any(|n| !(1..=512).contains(n)) {
        return Err("Invalid token count".into());
    }
    let mut indices = (0..lengths.len()).collect::<Vec<_>>();
    indices.sort_by_key(|&i| std::cmp::Reverse(lengths[i]));
    let mut plan = Vec::new();
    let mut rest = indices.as_slice();
    while let Some(&i) = rest.first() {
        let width = lengths[i];
        let max = cap.min(2048 / width).min(1_048_576 / (width * width));
        let count = rest
            .iter()
            .take(max)
            .take_while(|&&j| lengths[j] * 2 >= width)
            .count();
        plan.push(rest[..count].to_vec());
        rest = &rest[count..];
    }
    Ok(plan)
}

fn pool(hidden: &Tensor, mask: &Tensor) -> Result<Vec<Vec<f32>>> {
    let weights = mask.to_dtype(DType::F32)?.unsqueeze(2)?;
    let sums = hidden.broadcast_mul(&weights)?.sum(1)?;
    let means = sums.broadcast_div(&weights.sum(1)?)?;
    Ok(means
        .broadcast_div(&means.sqr()?.sum_keepdim(1)?.sqrt()?)?
        .to_vec2()?)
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
    model.encode(&["test".into()], 1)?;
    writeln!(
        out,
        "{}",
        json!({"ready":true,"backend":"candle","peak_mib":peak_mib()})
    )?;
    out.flush()?;
    while let Some(line) = frame(&mut input, 32 << 20)? {
        let batch: Batch = serde_json::from_slice(&line)?;
        if batch.texts.is_empty() || batch.texts.len() > profile.request_limit() {
            return Err("Invalid batch".into());
        }
        let rows = model.encode(&batch.texts, profile.batch)?;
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plans_bound_padded_tokens_and_attention_and_preserve_indices() -> Result<()> {
        let lengths = [512, 12, 12, 512, 1, 511, 512, 512, 512];
        let plan = groups(&lengths, 8)?;
        assert_eq!(plan, [vec![0, 3, 6, 7], vec![8, 5], vec![1, 2], vec![4]]);
        assert!(groups(&[513], 4).is_err());
        assert!(groups(&[0], 1).is_err());
        assert!(groups(&[3], 0).is_err());
        assert_eq!(groups(&[5, 1, 3], 1)?, [vec![0], vec![2], vec![1]]);
        Ok(())
    }

    #[test]
    fn masked_pool_excludes_padding_and_normalizes_each_row() -> Result<()> {
        let hidden = Tensor::new(
            &[[[3f32, 4.], [3., 4.]], [[0., 2.], [99., 0.]]],
            &Device::Cpu,
        )?;
        let mask = Tensor::new(&[[1u32, 1], [1, 0]], &Device::Cpu)?;
        let rows = pool(&hidden, &mask)?;
        assert_eq!(rows, [vec![0.6, 0.8], vec![0., 1.]]);
        Ok(())
    }
}
