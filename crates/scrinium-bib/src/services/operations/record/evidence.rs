//! Evidence for one selected submission, separate from local defaults and write permissions.
use super::*;
use sha2::{Digest, Sha256};

pub(super) fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn digest(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

#[derive(Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Evidence {
    pub sources: Vec<(String, String)>,
    pub drift: bool,
    pub incomplete: bool,
    pub missing: Vec<String>,
    pub conflicts: Vec<String>,
    pub output_sha256: Option<String>,
    pub effective: Option<Style>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receipt: Option<receipts::Match>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inputs: Option<std::collections::BTreeMap<String, String>>,
    pub metadata_warning: bool,
    pub external_sha256: Option<String>,
    pub working: bool,
}

impl Evidence {
    pub(super) fn valid(&self) -> bool {
        self.sources.len() <= 25_000
            && self
                .sources
                .iter()
                .all(|(name, sha)| portable::basename(name) && digest(sha))
            && self
                .output_sha256
                .iter()
                .chain(&self.external_sha256)
                .all(|sha| digest(sha))
            && self.conflicts.iter().all(|k| quarto::valid_key(k))
            && self.missing.iter().all(|key| {
                if self.working {
                    quarto::scan::observed_key(key)
                } else {
                    quarto::valid_key(key)
                }
            })
            && self.inputs.as_ref().is_none_or(|map| {
                map.len() <= crate::services::papers::MAX_WORKS
                    && map
                        .iter()
                        .all(|(key, sha)| quarto::valid_key(key) && digest(sha))
            })
            && self
                .receipt
                .as_ref()
                .is_none_or(|r| self.output_sha256.is_some() && r.valid(self.effective.as_ref()))
            && self
                .effective
                .as_ref()
                .is_none_or(|style| style.valid() && self.output_sha256.is_some())
    }

    pub(super) fn blocked(&self) -> bool {
        self.incomplete || self.drift || !self.missing.is_empty()
    }
}

impl Snapshot {
    pub(super) fn references_digest(&self) -> Outcome<String> {
        let raw = match &self.evidence.inputs {
            Some(inputs) => serde_json::to_vec(&(inputs, &self.syntax)),
            None => serde_json::to_vec(&(&self.entries, &self.syntax)),
        }
        .map_err(|_| BAD)?;
        Ok(hash(&raw))
    }

    pub(super) fn associate(&mut self, root: &Path, file: &Path) -> Outcome<()> {
        let sha = store::fingerprint(file)?;
        if sha == self.target_sha256 || self.evidence.sources.iter().any(|(_, s)| s == &sha) {
            return Err("record-output-error");
        }
        let is_doc = store::ProjectFormat::manuscript(file).is_some();
        if is_doc {
            self.evidence.metadata_warning |=
                crate::services::word_documents::inspect_privacy(file)
                    .map_or(true, |result| result.is_some());
        }
        let (receipt, effective) = if matches!(self.format, store::ProjectFormat::Quarto(_)) {
            (None, None)
        } else {
            receipts::lookup(root, &sha, self)?
        };
        if store::fingerprint(file)? != sha {
            return Err(CHANGED);
        }
        self.evidence.receipt = receipt;
        self.evidence.effective = effective;
        self.evidence.output_sha256 = Some(sha);
        Ok(())
    }

    pub(super) fn summary(&self) -> String {
        let ev = &self.evidence;
        let msg = if ev.blocked() {
            "record-block"
        } else if self.positions.is_none() {
            "record-unscanned"
        } else if !ev.conflicts.is_empty()
            || ev.metadata_warning
            || matches!(
                ev.receipt,
                Some(receipts::Match::Ambiguous(_) | receipts::Match::Legacy)
            )
        {
            "record-needs-review"
        } else {
            "record-clear"
        };
        let mut lines = vec![format!(
            "{}   {}   {}   {}  {}",
            label(msg),
            self.format.label(),
            self.target,
            label("record-refs"),
            self.entries.len() + self.external.len()
        )];
        if ev.drift {
            lines.push(label("record-drift").into());
        }
        if ev.incomplete {
            lines.push(label(INCOMPLETE).into());
        }
        for (keys, flag) in [
            (&ev.missing, "record-unresolved"),
            (&ev.conflicts, "record-conflicts"),
        ] {
            if !keys.is_empty() {
                lines.push(format!("{}   {}", label(flag), keys.len()));
                for key in keys.iter().take(100) {
                    let site = self
                        .positions
                        .iter()
                        .flatten()
                        .find(|pos| pos.key == *key)
                        .map(|p| format!("{}  L{}", p.source, p.line))
                        .unwrap_or_default();
                    lines.push(format!("{key}   {site}"));
                }
            }
        }
        if ev.metadata_warning {
            lines.push(label("record-metadata").into());
        }
        if let Some(style) = &ev.effective {
            lines.push(format!(
                "{}  {}  {}  {}",
                label("record-applied"),
                style.id,
                style.revision,
                style.locale
            ));
        } else {
            lines.push(label("record-not-rendered").into());
        }
        if let Some(receipt) = &ev.receipt {
            receipt.describe(&mut lines);
        }
        if let Some(sha) = &ev.output_sha256 {
            lines.push(format!("SHA-256  {sha}"));
        }
        lines.join("\n")
    }
}

pub(super) fn receipts() -> PathBuf {
    crate::config::config_dir().join("submission-receipts")
}
