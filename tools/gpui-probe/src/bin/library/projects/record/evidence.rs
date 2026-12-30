//! Evidence for one selected submission, separate from local defaults and write permissions.
use super::*;
use reference_word_docx::review::Revision;
use sha2::{Digest, Sha256};
use std::{fs, io::Write};

fn hash(bytes: &[u8]) -> String {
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
    pub metadata_warning: bool,
    pub external_sha256: Option<String>,
    pub working: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    source: String,
    output: String,
    references: String,
    style: Style,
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
            && self
                .missing
                .iter()
                .chain(&self.conflicts)
                .all(|k| quarto::valid_key(k))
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
    fn references_digest(&self) -> Outcome<String> {
        Ok(hash(
            &serde_json::to_vec(&(&self.entries, &self.syntax)).map_err(|_| BAD)?,
        ))
    }

    pub(super) fn associate(&mut self, root: &Path, file: &Path) -> Outcome<()> {
        let sha = store::fingerprint(file)?;
        if sha == self.target_sha256 || self.evidence.sources.iter().any(|(_, s)| s == &sha) {
            return Err("record-output-error");
        }
        let receipt = crate::config::legacy_text(&root.join(format!("{sha}.json")), 32 * 1024)
            .map_err(|_| BAD)?
            .and_then(|s| serde_json::from_str::<Receipt>(&s).ok());
        let is_doc = store::ProjectFormat::manuscript(file).is_some();
        if is_doc {
            self.evidence.metadata_warning |= crate::word_documents::inspect_privacy(file)
                .map_or(true, |result| result.is_some());
        }
        if !matches!(self.format, store::ProjectFormat::Quarto(_))
            && let Some(saved) = receipt
        {
            if saved.output != sha
                || saved.source != self.target_sha256
                || saved.references != self.references_digest()?
                || !saved.style.valid()
            {
                return Err("record-output-error");
            }
            self.evidence.effective = Some(saved.style);
        }
        if store::fingerprint(file)? != sha {
            return Err(CHANGED);
        }
        self.evidence.output_sha256 = Some(sha);
        Ok(())
    }

    pub(super) fn summary(&self) -> String {
        let ev = &self.evidence;
        let msg = if ev.blocked() {
            "record-block"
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
        if self.positions.is_none() {
            lines.push(label("record-unscanned").into());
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
        if let Some(sha) = &ev.output_sha256 {
            lines.push(format!("SHA-256  {sha}"));
        }
        lines.join("\n")
    }
}

pub(super) fn receipts() -> PathBuf {
    crate::config::config_dir().join("submission-receipts")
}

// Store only checksums and the actual style. No local paths or private source text.
pub(super) fn remember(
    root: &Path,
    snapshot: &Snapshot,
    destination: &Path,
    revision: &Revision,
) -> Outcome<()> {
    let receipt = Receipt {
        source: snapshot.target_sha256.clone(),
        output: store::fingerprint(destination)?,
        references: snapshot.references_digest()?,
        style: Style {
            id: revision.id.clone(),
            revision: revision.revision.clone(),
            locale: revision.locale.clone(),
        },
    };
    if !receipt.style.valid() {
        return Err(BAD);
    }
    fs::create_dir_all(root).map_err(|_| WRITE)?;
    let mut temp = tempfile::NamedTempFile::new_in(root).map_err(|_| WRITE)?;
    temp.write_all(&serde_json::to_vec(&receipt).map_err(|_| BAD)?)
        .map_err(|_| WRITE)?;
    temp.as_file().sync_all().map_err(|_| WRITE)?;
    temp.persist(root.join(format!("{}.json", receipt.output)))
        .map_err(|_| WRITE)?;
    Ok(())
}
