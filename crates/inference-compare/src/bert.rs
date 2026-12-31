//! BERT small, inference only. The vocabulary stays on the host for both devices.
use crate::input::{Forward, Result};
use burn::tensor::{Device, Tensor, TensorData, activation};
use safetensors::SafeTensors;
const H: usize = 384;

#[cfg(feature = "gpu")]
pub(super) fn gpu(bytes: Vec<u8>) -> Result<Forward> {
    use burn::tensor::DeviceKind;
    let kind = match std::env::var("SCRINIUM_GPU_KIND").as_deref() {
        Ok("integrated") => DeviceKind::IntegratedGpu(0),
        Ok("discrete") | Err(_) => DeviceKind::DiscreteGpu(0),
        _ => return Err("Choose integrated or discrete".into()),
    };
    let (device, setup) = Device::wgpu_options()
        .device_kind(kind)
        .init_with_setup()
        .map_err(|e| format!("GPU initialization failed: {e}"))?;
    use burn::tensor::wgpu::wgpu::DeviceType;
    let info = setup.adapter.get_info();
    let physical = matches!(
        info.device_type,
        DeviceType::DiscreteGpu | DeviceType::IntegratedGpu
    );
    let limits = setup.device.limits();
    let bytes_limit = usize::try_from(
        limits
            .max_storage_buffer_binding_size
            .min(limits.max_buffer_size),
    )?;
    crate::input::limits(physical, bytes_limit, 1, 1)?;
    let mut run = load(bytes, device)?;
    Ok(Box::new(move |input| input.bounded(bytes_limit, &mut run)))
}

fn floats(data: &[u8]) -> impl Iterator<Item = f32> + '_ {
    data.as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
}

struct Weights<'a> {
    file: SafeTensors<'a>,
    device: &'a Device,
}

impl Weights<'_> {
    fn tensor<const D: usize>(&self, name: &str, shape: [usize; D]) -> Result<Tensor<D>> {
        let view = self.file.tensor(name)?;
        if view.shape() != shape || view.dtype() != safetensors::Dtype::F32 {
            return Err("Invalid parameter".into());
        }
        Ok(Tensor::from_data(
            TensorData::new(floats(view.data()).collect::<Vec<_>>(), shape),
            self.device,
        ))
    }
    fn norm(&self, name: &str) -> Result<Norm> {
        Ok(Norm {
            weight: self
                .tensor(&format!("{name}.weight"), [H])?
                .reshape([1, 1, H]),
            bias: self
                .tensor(&format!("{name}.bias"), [H])?
                .reshape([1, 1, H]),
        })
    }
    fn linear(&self, name: &str, i: usize, o: usize) -> Result<Linear> {
        Ok(Linear {
            weight: self
                .tensor(&format!("{name}.weight"), [o, i])?
                .transpose()
                .reshape([1, i, o]),
            bias: self
                .tensor(&format!("{name}.bias"), [o])?
                .reshape([1, 1, o]),
        })
    }
    fn layer(&self, i: usize) -> Result<Layer> {
        let name = format!("encoder.layer.{i}");
        Ok(Layer {
            query: self.linear(&format!("{name}.attention.self.query"), H, H)?,
            key: self.linear(&format!("{name}.attention.self.key"), H, H)?,
            value: self.linear(&format!("{name}.attention.self.value"), H, H)?,
            attention: self.linear(&format!("{name}.attention.output.dense"), H, H)?,
            first: self.norm(&format!("{name}.attention.output.LayerNorm"))?,
            hidden: self.linear(&format!("{name}.intermediate.dense"), H, 4 * H)?,
            output: self.linear(&format!("{name}.output.dense"), 4 * H, H)?,
            last: self.norm(&format!("{name}.output.LayerNorm"))?,
        })
    }
}

struct Norm {
    weight: Tensor<3>,
    bias: Tensor<3>,
}
impl Norm {
    fn apply(&self, x: Tensor<3>) -> Tensor<3> {
        let centered = x.clone() - x.mean_dim(2);
        let var = (centered.clone() * centered.clone()).mean_dim(2);
        centered / (var + 1e-12).sqrt() * self.weight.clone() + self.bias.clone()
    }
}
struct Linear {
    weight: Tensor<3>,
    bias: Tensor<3>,
}
impl Linear {
    fn apply(&self, x: Tensor<3>) -> Tensor<3> {
        x.matmul(self.weight.clone()) + self.bias.clone()
    }
}
struct Layer {
    query: Linear,
    key: Linear,
    value: Linear,
    attention: Linear,
    first: Norm,
    hidden: Linear,
    output: Linear,
    last: Norm,
}
impl Layer {
    fn apply(&self, x: Tensor<3>, mask: Tensor<4>) -> Tensor<3> {
        let [n, l, _] = x.dims();
        let split = |linear: &Linear| {
            linear
                .apply(x.clone())
                .reshape([n, l, 12, 32])
                .swap_dims(1, 2)
        };
        let scores =
            split(&self.query).matmul(split(&self.key).swap_dims(2, 3)) / 32f32.sqrt() + mask;
        let context = activation::softmax(scores, 3)
            .matmul(split(&self.value))
            .swap_dims(1, 2)
            .reshape([n, l, H]);
        let a = self.first.apply(x + self.attention.apply(context));
        let hidden = activation::gelu(self.hidden.apply(a.clone()));
        self.last.apply(a + self.output.apply(hidden))
    }
}

pub(super) fn load(bytes: Vec<u8>, device: Device) -> Result<Forward> {
    let w = Weights {
        file: SafeTensors::deserialize(&bytes)?,
        device: &device,
    };
    let layers = (0..12).map(|i| w.layer(i)).collect::<Result<Vec<_>>>()?;
    let norm = w.norm("embeddings.LayerNorm")?;
    // Copy just the vocabulary and release the serialized layers after setup.
    let table = |key: &str| -> Result<Vec<u8>> {
        let t = w.file.tensor(key)?;
        if t.dtype() != safetensors::Dtype::F32 || t.shape().last() != Some(&H) {
            return Err("Invalid embedding table".into());
        }
        Ok(t.data().to_vec())
    };
    let words = table("embeddings.word_embeddings.weight")?;
    let positions = table("embeddings.position_embeddings.weight")?;
    let types = table("embeddings.token_type_embeddings.weight")?;
    Ok(Box::new(move |b| {
        let mut data = Vec::with_capacity(b.ids.len() * H);
        for (j, &id) in b.ids.iter().enumerate() {
            let word = usize::try_from(id)? * H * 4;
            let pos = (j % b.width) * H * 4;
            let a = words.get(word..word + H * 4).ok_or("Word index")?;
            let p = positions.get(pos..pos + H * 4).ok_or("Position index")?;
            data.extend(
                floats(a)
                    .zip(floats(&types))
                    .zip(floats(p))
                    .map(|((a, b), c)| a + b + c),
            );
        }
        let mut x = norm.apply(Tensor::from_data(
            TensorData::new(data, [b.n, b.width, H]),
            &device,
        ));
        let mask = b
            .mask
            .iter()
            .map(|&v| if v == 1 { 0f32 } else { -10000. })
            .collect::<Vec<_>>();
        let mask = Tensor::from_data(TensorData::new(mask, [b.n, 1, 1, b.width]), &device);
        for layer in &layers {
            x = layer.apply(x, mask.clone());
        }
        x.into_data()
            .try_into_vec::<f32>()
            .map_err(|e| format!("Readback: {e:?}").into())
    }))
}
