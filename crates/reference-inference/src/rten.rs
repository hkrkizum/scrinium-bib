//! RTen E5-small INT8. Dynamic quantization must see only one sequence.
use super::error::NativeResult as Result;
use super::model::unit;
use rten::{Model, NodeId};
use rten_tensor::{Tensor, prelude::*};
use tokenizers::Tokenizer;

pub(super) struct Small {
    tokenizer: Tokenizer,
    graph: Model,
    ids: NodeId,
    mask: NodeId,
    types: Option<NodeId>,
    output: NodeId,
}

impl Small {
    pub(super) fn load(tokenizer: Tokenizer, weights: Vec<u8>) -> Result<Self> {
        let graph = Model::load(weights)?;
        Ok(Self {
            ids: graph.node_id("input_ids")?,
            mask: graph.node_id("attention_mask")?,
            types: graph.node_id("token_type_ids").ok(),
            output: *graph.output_ids().first().ok_or("Missing ONNX output")?,
            graph,
            tokenizer,
        })
    }

    pub(super) fn encode(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        let [text] = texts else {
            return Err("Expected one input for dynamic INT8".into());
        };
        if text.trim().is_empty() {
            return Err("Missing input".into());
        }
        let tokens = self.tokenizer.encode(text.as_str(), true)?;
        let width = tokens.len();
        if !(1..=512).contains(&width) {
            return Err("Invalid token count".into());
        }
        let ids = tokens
            .get_ids()
            .iter()
            .copied()
            .map(i32::try_from)
            .collect::<std::result::Result<Vec<_>, _>>()?;
        // No padding. Every token, including the two special tokens, is visible.
        let shape = &[1, width][..];
        let mut inputs = vec![
            (self.ids, Tensor::from_data(shape, ids).into()),
            (
                self.mask,
                Tensor::from_data(shape, vec![1i32; width]).into(),
            ),
        ];
        if let Some(types) = self.types {
            inputs.push((types, Tensor::<i32>::zeros(shape).into()));
        }
        let [output] = self.graph.run_n(inputs, [self.output], None)?;
        let hidden = output
            .into_tensor::<f32>()
            .ok_or("Expected FP32 token embeddings")?;
        if hidden.shape() != [1, width, 384] {
            return Err("Unexpected E5 output shape".into());
        }
        let mut row = vec![0f32; 384];
        for token in hidden.into_data().as_chunks::<384>().0 {
            for (sum, value) in row.iter_mut().zip(token) {
                *sum += value;
            }
        }
        for x in &mut row {
            *x /= width as f32;
        }
        let norm = row.iter().map(|x| x * x).sum::<f32>().sqrt();
        if !norm.is_finite() || norm <= 0. {
            return Err("Invalid E5 output".into());
        }
        for x in &mut row {
            *x /= norm;
        }
        if !unit(&row, 384) {
            return Err("Invalid normalized embedding".into());
        }
        Ok(vec![row])
    }
}
