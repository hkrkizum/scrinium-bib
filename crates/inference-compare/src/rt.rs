//! RTen CPU execution of the official ONNX graph.
use crate::input::{Forward, Result};
use rten_tensor::{Tensor, prelude::*};
pub(super) fn load(data: Vec<u8>) -> Result<Forward> {
    let model = rten::Model::load(data)?;
    let ids = model.node_id("input_ids")?;
    let mask = model.node_id("attention_mask")?;
    let types = model.node_id("token_type_ids").ok();
    let output = *model.output_ids().first().ok_or("No output")?;
    Ok(Box::new(move |b| {
        let shape = &[b.n, b.width][..];
        let mut inputs = vec![
            (ids, Tensor::from_data(shape, b.ids.clone()).into()),
            (mask, Tensor::from_data(shape, b.mask.clone()).into()),
        ];
        if let Some(id) = types {
            inputs.push((id, Tensor::<i32>::zeros(shape).into()));
        }
        let [y] = model.run_n(inputs, [output], None)?;
        let result = y.into_tensor::<f32>().ok_or("Expected FP32 output")?;
        if result.shape() != [b.n, b.width, 384] {
            return Err("Unexpected output".into());
        }
        Ok(result.into_data())
    }))
}
