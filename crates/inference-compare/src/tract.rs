//! Preserve dynamic sequence lengths in one optimized plan.
use crate::input::{Forward, Result};
use tract_onnx::prelude::*;
pub(super) fn load(data: Vec<u8>) -> Result<Forward> {
    let net = tract_onnx::onnx().model_for_read(&mut &data[..])?;
    let names = net
        .input_outlets()?
        .iter()
        .map(|id| net.node(id.node).name.clone())
        .collect::<Vec<_>>();
    let plan = net.into_optimized()?.into_runnable()?;
    Ok(Box::new(move |b| {
        let mut inputs = tvec![];
        for name in &names {
            let values = match name.as_str() {
                "input_ids" => b.ids.iter().copied().map(i64::from).collect(),
                "attention_mask" => b.mask.iter().copied().map(i64::from).collect(),
                "token_type_ids" => vec![0i64; b.ids.len()],
                _ => return Err("Unexpected input".into()),
            };
            inputs.push(Tensor::from_shape(&[b.n, b.width], &values)?.into());
        }
        let result = plan.run(inputs)?;
        let output = result.first().ok_or("No output")?;
        if output.shape() != [b.n, b.width, 384] {
            return Err("Unexpected output".into());
        }
        Ok(output
            .to_plain_array_view::<f32>()?
            .iter()
            .copied()
            .collect())
    }))
}
