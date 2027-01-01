//! Offline E5-small inference inside a disposable copy of the desktop executable.
use super::error::NativeResult as Result;
use super::model::unit;
use candle_core::{DType, Device, Tensor};
use candle_nn::VarBuilder;
use candle_transformers::models::bert::{BertModel, Config};
use tokenizers::Tokenizer;

pub(super) struct Small {
    tokenizer: Tokenizer,
    bert: BertModel,
}

impl Small {
    pub(super) fn load(tokenizer: Tokenizer, weights: Vec<u8>) -> Result<Self> {
        // This preset has fixed dimensions. Never deserialize a user-supplied graph.
        let config = Config {
            vocab_size: 250037,
            hidden_size: 384,
            intermediate_size: 1536,
            ..Config::default()
        };
        let vb = VarBuilder::from_buffered_safetensors(weights, DType::F32, &Device::Cpu)?;
        let bert = BertModel::load(vb, &config)?;
        Ok(Self { tokenizer, bert })
    }

    pub(super) fn encode(&self, texts: &[String], cap: usize) -> Result<Vec<Vec<f32>>> {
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
