//! Rust frontend to the pinned native ORT CPU package.
use crate::input::{Forward, Result};
use ort::{session::Session, value::Tensor};
#[cfg(feature = "ort-dynamic")]
fn runtime_path(path: Option<std::ffi::OsString>) -> Result<std::path::PathBuf> {
    let path = std::path::PathBuf::from(path.ok_or("Missing ORT_DYLIB_PATH")?);
    if !path.is_absolute() || !path.is_file() {
        return Err("Require an absolute ORT library path".into());
    }
    Ok(path)
}

pub(super) fn load(data: Vec<u8>, threads: usize) -> Result<Forward> {
    #[cfg(feature = "ort-dynamic")]
    if !ort::init_from(runtime_path(std::env::var_os("ORT_DYLIB_PATH"))?)?.commit() {
        return Err("ORT already initialized".into());
    }
    let mut session = Session::builder()?
        .with_intra_threads(threads)
        .map_err(|e| e.to_string())?
        .with_inter_threads(1)
        .map_err(|e| e.to_string())?
        .commit_from_memory(&data)?;
    let names = session
        .inputs()
        .iter()
        .map(|p| p.name().to_string())
        .collect::<Vec<_>>();
    Ok(Box::new(move |b| {
        let mut inputs = Vec::new();
        for name in &names {
            let values = match name.as_str() {
                "input_ids" => b.ids.iter().copied().map(i64::from).collect(),
                "attention_mask" => b.mask.iter().copied().map(i64::from).collect(),
                "token_type_ids" => vec![0i64; b.ids.len()],
                _ => return Err("Unexpected input".into()),
            };
            inputs.push((name.as_str(), Tensor::from_array(([b.n, b.width], values))?));
        }
        let outputs = session.run(inputs)?;
        let (shape, y) = outputs[0].try_extract_tensor::<f32>()?;
        if **shape != [b.n as i64, b.width as i64, 384] {
            return Err("Unexpected output".into());
        }
        Ok(y.to_vec())
    }))
}

#[cfg(all(test, feature = "ort-dynamic"))]
mod tests {
    #[cfg(not(feature = "ort-static"))]
    #[test]
    fn dynamic_mode_does_not_enable_the_static_runtime_api() {
        assert_eq!(ort::MINOR_VERSION, 23);
    }

    #[test]
    fn loader_requires_an_explicit_absolute_path() {
        assert!(super::runtime_path(None).is_err());
        assert!(super::runtime_path(Some("libonnxruntime.so".into())).is_err());
    }
}
