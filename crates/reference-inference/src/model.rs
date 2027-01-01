//! Validated data only. A model profile cannot select an executable.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
/// A data-only profile. Call validate after editing a field or deserializing.
pub struct Model {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    /// Select the pinned Candle FP32 preset.
    pub candle: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    /// Select the pinned RTen INT8 preset.
    pub rten: bool,
    /// Human-readable model identifier.
    pub name: String,
    /// Pinned model revision.
    pub revision: String,
    /// Local path to the weights.
    pub model: PathBuf,
    /// Local path to the tokenizer configuration.
    pub tokenizer: PathBuf,
    /// Expected lowercase digest of the weights.
    pub model_sha256: String,
    /// Expected lowercase digest of the tokenizer.
    pub tokenizer_sha256: String,
    /// Number of scalar components in a vector.
    pub dimension: usize,
    /// Maximum sequence length in tokens.
    pub max_length: usize,
    /// Weight precision.
    pub precision: String,
    /// Reduction of token embeddings to a single vector.
    pub pooling: String,
    /// Normalization applied after pooling.
    pub normalization: String,
    /// Similarity metric used for this profile.
    pub distance: String,
    /// Prefix for free-text queries.
    pub query_prefix: String,
    /// Prefix for corpus entries.
    pub passage_prefix: String,
    /// Prefix for recommendation seeds.
    pub recommendation_prefix: String,
    #[serde(default = "one")]
    /// CPU thread limit per worker.
    pub threads: usize,
    #[serde(default = "one")]
    /// Maximum number of rows per inference step.
    pub batch: usize,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    /// Allow background index preparation.
    pub automatic: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    /// Include extracted PDF text in background preparation.
    pub include_pdf: bool,
}
fn one() -> usize {
    1
}

/// Return a lowercase SHA-256 digest for a model file or cache key.
pub fn digest(data: impl AsRef<[u8]>) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut hex = String::with_capacity(64);
    for byte in Sha256::digest(data) {
        hex.push(char::from(HEX[(byte >> 4) as usize]));
        hex.push(char::from(HEX[(byte & 15) as usize]));
    }
    hex
}

/// Check the vector dimension and the tolerance for unit length.
pub fn unit(v: &[f32], dimension: usize) -> bool {
    v.len() == dimension
        && (v.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>() - 1.).abs() < 0.001
}

impl Model {
    // Existing numbers identify the original ORT and Candle presets.
    /// Preset identifier for RTen INT8.
    pub const STANDARD: usize = 6;

    /// Protocol identifier expected in the worker handshake.
    pub fn backend(&self) -> &'static str {
        if self.rten {
            "rten"
        } else if self.candle {
            "candle"
        } else {
            "python-ort"
        }
    }

    // Candle can sort a short lookahead window before choosing tensor shapes.
    // Keep interactive queries, singletons and external protocols unchanged.
    /// Maximum number of rows per request, including Candle lookahead.
    pub fn request_limit(&self) -> usize {
        if self.candle && self.batch > 1 {
            self.batch.max(self.batch.saturating_mul(4).min(16))
        } else {
            self.batch
        }
    }

    /// Resolve a built-in profile, preferring an existing named INT8 graph.
    pub fn preset(i: usize, root: &Path) -> Result<Self, String> {
        let named = matches!(i, 0 | 2 | Self::STANDARD)
            && root.join("model_qint8_avx512_vnni.onnx").is_file();
        Self::profile(i, root, named)
    }

    fn profile(i: usize, root: &Path, named: bool) -> Result<Self, String> {
        if i == Self::STANDARD {
            let mut profile = Self::profile(0, root, named)?;
            profile.rten = true;
            return Ok(profile);
        }
        if i == 5 {
            let mut profile = Self::profile(1, root, false)?;
            profile.candle = true;
            profile.model = root.join("model.safetensors");
            profile.model_sha256 =
                "1a55775f53449dac10a2bcbc312469fac40b96d53198c407081a831f81c98477".into();
            return Ok(profile);
        }
        let (name, revision, tokenizer, dimension) = match i {
            0 | 1 => (
                "intfloat/multilingual-e5-small",
                "614241f622f53c4eeff9890bdc4f31cfecc418b3",
                "0b44a9d7b51c3c62626640cda0e2c2f70fdacdc25bbbd68038369d14ebdf4c39",
                384,
            ),
            2 | 3 => (
                "intfloat/multilingual-e5-base",
                "d128750597153bb5987e10b1c3493a34e5a4502a",
                "62c24cdc13d4c9952d63718d6c9fa4c287974249e16b7ade6d5a85e7bbb75626",
                768,
            ),
            _ => return Err("Unknown E5 preset".into()),
        };
        let weights = [
            "dd476dd0c2514e9b9be83aeb3853fac0763e0bdf4a71645407587d77c48a2d88",
            "ca456c06b3a9505ddfd9131408916dd79290368331e7d76bb621f1cba6bc8665",
            "2523551878658b305550d8759443822dbfda9ed9c8012ef2c354ba2c5b9de503",
            "84a4d426f7e87a6bf5bf195f0bae2c4a7d15f675b23ca96f42fab8326d7a77aa",
        ];
        let quantized = i.is_multiple_of(2);
        let int8 = root.join("model_qint8_avx512_vnni.onnx");
        Ok(Self {
            candle: false,
            rten: false,
            name: name.into(),
            revision: revision.into(),
            dimension,
            model: if quantized && named {
                int8
            } else {
                root.join("model.onnx")
            },
            tokenizer: root.join("tokenizer.json"),
            model_sha256: weights[i].into(),
            tokenizer_sha256: tokenizer.into(),
            precision: if quantized { "int8" } else { "fp32" }.into(),
            max_length: 512,
            pooling: "mean".into(),
            normalization: "l2".into(),
            distance: "cosine".into(),
            query_prefix: "query: ".into(),
            passage_prefix: "passage: ".into(),
            recommendation_prefix: "query: ".into(),
            threads: 1,
            batch: 1,
            automatic: false,
            include_pdf: false,
        })
    }

    /// Resolve and validate a local profile or preset with the specified CPU limits.
    pub fn load(i: usize, path: &Path, threads: usize, batch: usize) -> Result<Self, String> {
        if !path.is_absolute() {
            return Err("Choose an absolute local path".into());
        }
        let mut m = if i == 4 {
            if !path.is_file() || path.metadata().map_err(|e| e.to_string())?.len() > 65536 {
                return Err("Choose a local profile TOML (max 64 KiB)".into());
            }
            let mut spec: Self =
                toml::from_str(&std::fs::read_to_string(path).map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())?;
            if spec.candle || spec.rten {
                return Err("Use the built-in Rust preset".into());
            }
            let parent = path.parent().ok_or("Missing parent directory")?;
            spec.model = parent.join(spec.model);
            spec.tokenizer = parent.join(spec.tokenizer);
            spec
        } else {
            Self::preset(i, path)?
        };
        m.threads = threads;
        m.batch = batch;
        m.validate()?;
        Ok(m)
    }

    /// Check the profile without opening files or starting an engine.
    pub fn validate(&self) -> Result<(), String> {
        if self.candle || self.rten {
            let root = self.model.parent().ok_or("Missing model folder")?;
            let mut pinned =
                Self::profile(if self.rten { Self::STANDARD } else { 5 }, root, false)?;
            if self.rten {
                if self.batch != 1 {
                    return Err("RTen INT8 requires batch size 1".into());
                }
                // Adding the named variant later must not invalidate an existing selection.
                if self.model == root.join("model.onnx")
                    || self.model == root.join("model_qint8_avx512_vnni.onnx")
                {
                    pinned.model = self.model.clone();
                }
            }
            pinned.threads = self.threads;
            pinned.batch = self.batch;
            pinned.automatic = self.automatic;
            pinned.include_pdf = self.include_pdf;
            if self != &pinned {
                return Err("Unsupported native model profile".into());
            }
        }
        let hash = |s: &str| {
            s.len() == 64
                && s.bytes()
                    .all(|x| x.is_ascii_hexdigit() && !x.is_ascii_uppercase())
        };
        if !hash(&self.model_sha256) || !hash(&self.tokenizer_sha256) {
            return Err("Expected two lowercase SHA-256 hashes".into());
        }
        // Reserve space for the full generation hash in a 512-byte review label.
        if self.label().len() > 445
            || self.name.trim() != self.name
            || self.revision.trim() != self.revision
        {
            return Err("Model identity too long or surrounded by whitespace".into());
        }
        if !self.model.is_absolute()
            || !self.tokenizer.is_absolute()
            || [&self.name, &self.revision]
                .iter()
                .any(|x| x.trim().is_empty())
            || [
                &self.query_prefix,
                &self.passage_prefix,
                &self.recommendation_prefix,
                &self.name,
                &self.revision,
            ]
            .iter()
            .any(|x| x.len() > 256 || x.chars().any(char::is_control))
        {
            return Err("Invalid local model path, name, revision or prefix".into());
        }
        if !(1..=64).contains(&self.threads)
            || !(1..=64).contains(&self.batch)
            || !(1..=32768).contains(&self.dimension)
            || !(16..=65536).contains(&self.max_length)
        {
            return Err(
                "Check CPU threads and batch (1-64), length (16-65536) and dimension (1-32768)"
                    .into(),
            );
        }
        if !matches!(self.precision.as_str(), "int8" | "fp32")
            || !matches!(self.pooling.as_str(), "mean" | "cls")
            || self.distance != "cosine"
            || self.normalization != "l2"
        {
            return Err("Expected int8/fp32, mean/cls, l2, cosine".into());
        }
        Ok(())
    }

    /// Identify a built-in generation independently of its file location.
    pub fn preset_index(&self) -> Option<usize> {
        let base = self.model.parent()?;
        let generation = self.generation().ok()?;
        [0, 1, 2, 3, 5, Self::STANDARD].into_iter().find(|&i| {
            Self::profile(i, base, false)
                .and_then(|m| m.generation())
                .is_ok_and(|key| key == generation)
        })
    }

    /// Format the model identity for a review.
    pub fn label(&self) -> String {
        format!(
            "{}{} {} / {}D / {}",
            if self.rten {
                "RTen "
            } else if self.candle {
                "Candle "
            } else {
                ""
            },
            self.name,
            self.precision.to_ascii_uppercase(),
            self.dimension,
            self.revision
        )
    }
    /// Identify equivalent embeddings independently of paths and throughput settings.
    pub fn generation(&self) -> Result<String, String> {
        self.validate()?;
        // Moving identical weights or changing throughput does not invalidate vectors.
        let mut canonical = self.clone();
        canonical.automatic = false;
        canonical.include_pdf = false;
        canonical.threads = 1;
        canonical.batch = 1;
        canonical.model.clear();
        canonical.tokenizer.clear();
        let engine = if self.rten {
            "rten-0.28.0-e5-int8-single/text-v1/pdf-chunks-v1"
        } else if self.candle {
            "candle-bert-cpu-v1/text-v1/pdf-chunks-v1"
        } else {
            "onnx-cpu/text-v1/pdf-chunks-v1"
        };
        let key = serde_json::to_vec(&(engine, canonical)).map_err(|e| e.to_string())?;
        Ok(digest(key))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rten_small_uses_the_official_graph_in_an_independent_space() -> Result<(), String> {
        let dir = std::env::temp_dir();
        let ort = Model::preset(0, &dir)?;
        let mut rust = Model::load(Model::STANDARD, &dir, 2, 1)?;
        assert_eq!(rust.backend(), "rten");
        assert_eq!(ort.backend(), "python-ort");
        assert!(rust.label().starts_with("RTen "));
        assert_eq!(rust.preset_index(), Some(Model::STANDARD));
        assert_eq!(rust.model_sha256, ort.model_sha256);
        assert_eq!(rust.precision, "int8");
        assert_ne!(rust.generation()?, ort.generation()?);
        assert_eq!(ort.preset_index(), Some(0));
        let saved = serde_json::to_string(&ort).map_err(|e| e.to_string())?;
        assert!(!saved.contains("rten"));
        let old: Model = serde_json::from_str(&saved).map_err(|e| e.to_string())?;
        assert_eq!(old.generation()?, ort.generation()?);
        let original = rust.generation()?;
        rust.threads = 1;
        rust.include_pdf = true;
        assert_eq!(rust.generation()?, original);
        rust.batch = 2;
        assert!(rust.validate().is_err());
        rust.batch = 1;
        rust.model_sha256 = "0".repeat(64);
        assert!(rust.validate().is_err());
        Ok(())
    }

    #[test]
    fn candle_lookahead_is_bounded_and_independent_of_generation() -> Result<(), String> {
        let mut model = Model::preset(5, &std::env::temp_dir())?;
        let original = model.generation()?;
        for (cap, window) in [(1, 1), (2, 8), (4, 16), (8, 16), (64, 64)] {
            model.batch = cap;
            assert_eq!(model.request_limit(), window);
            assert_eq!(model.generation()?, original);
        }
        let mut onnx = Model::preset(1, &std::env::temp_dir())?;
        onnx.batch = 4;
        assert_eq!(onnx.request_limit(), 4);
        Ok(())
    }
}
