//! Per-library model setup, trial receipts and guarded index maintenance.
use crate::{
    contracts::Query,
    services::{
        renderer,
        semantic::{self, Failure, Model, Probe, jobs},
    },
};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inputs {
    pub choice: usize,
    pub path: PathBuf,
    pub threads: usize,
    pub batch: usize,
    pub automatic: bool,
    pub pdf: bool,
}
impl Inputs {
    fn resolve(&self) -> Result<Model, String> {
        let batch = if self.choice == Model::STANDARD {
            1
        } else {
            self.batch
        };
        let mut m = Model::load(self.choice, &self.path, self.threads, batch)?;
        m.automatic = self.automatic;
        m.include_pdf = self.pdf;
        Ok(m)
    }
}
pub struct Preview {
    inputs: Inputs,
    pub model: Model,
    pub probe: Probe,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Try,
    Install,
    Disable,
    Clear,
    Discard,
    Inspect,
    Prune,
    Retry,
}

impl Preview {
    pub fn matches(&self, inputs: &Inputs) -> bool {
        &self.inputs == inputs
    }
}

pub enum Completion {
    Queued,
    Pruned(usize),
    Saved,
    Installed { reused: usize, total: usize },
}

type Current = Result<Arc<semantic::Settings>, Failure>;

pub enum Update {
    Preview(Arc<Preview>),
    Cleanup(semantic::Cleanup),
    // Reading back a successful change can fail independently of the commit.
    Done(Completion, Current),
}

pub enum Error {
    TrialRequired,
    Index(Failure),
}

impl From<Failure> for Error {
    fn from(value: Failure) -> Self {
        Self::Index(value)
    }
}

impl From<String> for Error {
    fn from(value: String) -> Self {
        Self::Index(Failure::Model(value))
    }
}

fn read_settings(path: &Path) -> Current {
    semantic::settings(path).map(Arc::new)
}

pub fn load(path: &Path) -> (Inputs, Current) {
    let current = read_settings(path);
    let mut inputs = Inputs {
        choice: Model::STANDARD,
        path: PathBuf::new(),
        threads: jobs::Budget::Balanced.current(),
        batch: 1,
        automatic: false,
        pdf: false,
    };
    if let Some(m) = current.as_ref().ok().and_then(|s| s.model.as_ref()) {
        inputs.automatic = m.automatic;
        inputs.pdf = m.include_pdf;
        inputs.threads = m.threads;
        inputs.batch = m.batch;
        if let Some(base) = m.model.parent() {
            let preset = m.preset_index();
            inputs.choice = preset.unwrap_or(4);
            if preset.is_some() {
                inputs.path = base.to_owned();
            }
        }
    }
    (inputs, current)
}

pub struct Request {
    pub path: PathBuf,
    pub query: Query,
    pub step: Step,
    pub selection: Inputs,
    pub shown: Option<Arc<semantic::Settings>>,
    pub trial: Option<Arc<Preview>>,
    pub cleanup: Option<Arc<semantic::Cleanup>>,
}

impl Request {
    pub fn run(
        self,
        stop: &AtomicBool,
        progress: impl FnMut(usize, Option<usize>),
    ) -> Result<Update, Error> {
        self.run_with_indexing(stop, &renderer::Indexing::default(), progress)
    }

    /// Keep trials, installation and deferred retries on the selected workers.
    pub fn run_with_indexing(
        self,
        stop: &AtomicBool,
        indexing: &renderer::Indexing,
        progress: impl FnMut(usize, Option<usize>),
    ) -> Result<Update, Error> {
        self.run_with(stop, indexing, progress, |path, change| {
            indexing.schedule(path, change)
        })
    }

    fn run_with(
        self,
        stop: &AtomicBool,
        indexing: &renderer::Indexing,
        progress: impl FnMut(usize, Option<usize>),
        schedule: impl FnOnce(&Path, jobs::Change),
    ) -> Result<Update, Error> {
        if stop.load(Ordering::Acquire) {
            return Err(Failure::Stopped.into());
        }
        let shown = self.shown.as_deref().ok_or(Failure::Stale)?;
        let path = &self.path;
        let trial = self
            .trial
            .as_ref()
            .filter(|p| p.matches(&self.selection))
            .ok_or(Error::TrialRequired);
        let ids = || semantic::literal::resolve(path, &self.query, None, false);
        let _priority = jobs::foreground();
        let done = |receipt| Update::Done(receipt, read_settings(path));
        let change = match self.step {
            Step::Retry => {
                let automatic = shown
                    .model
                    .as_ref()
                    .filter(|m| m.automatic)
                    .ok_or(Failure::NoModel)?;
                if semantic::active(path)?.as_ref() != Some(automatic) {
                    return Err(Failure::Stale.into());
                }
                schedule(path, jobs::Change::Reconcile(0));
                return Ok(done(Completion::Queued));
            }
            Step::Inspect | Step::Prune => {
                let approval = if self.step == Step::Prune {
                    Some(self.cleanup.as_deref().ok_or(Failure::Stale)?)
                } else {
                    None
                };
                let plan = semantic::inspect(path, shown, &ids()?, stop, approval)?;
                return Ok(if approval.is_none() {
                    Update::Cleanup(plan)
                } else {
                    done(Completion::Pruned(plan.count()))
                });
            }
            Step::Disable => semantic::Change::Disable,
            Step::Clear => semantic::Change::Clear,
            Step::Discard => semantic::Change::Discard(trial?.model.generation()?),
            Step::Try => {
                let model = self.selection.resolve()?;
                let probe =
                    indexing
                        .inference(path)
                        .prepare(&model, &ids()?, self.selection.pdf, stop)?;
                return Ok(Update::Preview(Arc::new(Preview {
                    inputs: self.selection,
                    model,
                    probe,
                })));
            }
            Step::Install => {
                let checked = &trial?.model;
                let model = self.selection.resolve()?;
                if checked.generation()? != model.generation()? {
                    return Err(Error::TrialRequired);
                }
                let stats = indexing.inference(path).install(
                    shown,
                    &model,
                    &ids()?,
                    self.selection.pdf,
                    stop,
                    progress,
                )?;
                return Ok(done(Completion::Installed {
                    reused: stats.reused,
                    total: stats.total,
                }));
            }
        };
        semantic::change(path, shown, change)?;
        Ok(done(Completion::Saved))
    }
}

/// Prepared on panel opening so repaint never probes hardware or model paths.
pub struct Options {
    pub threads: [usize; 3],
    pub downloads: Vec<Option<Download>>,
}

pub struct Download {
    pub url: String,
    pub files: &'static str,
    pub candle: bool,
    pub rten: bool,
}

pub fn options() -> Options {
    use crate::services::semantic::jobs::Budget;
    let threads = [Budget::Writing, Budget::Balanced, Budget::Burst].map(Budget::current);
    let downloads = (0..=Model::STANDARD)
        .map(|choice| {
            let model = Model::preset(choice, Path::new("")).ok()?;
            let folder = if model.candle { "" } else { "/onnx" };
            Some(Download {
                url: format!(
                    "https://huggingface.co/{}/tree/{}{folder}",
                    model.name, model.revision
                ),
                files: if model.candle {
                    "model.safetensors + tokenizer.json"
                } else if model.precision == "int8" {
                    "model_qint8_avx512_vnni.onnx + tokenizer.json"
                } else {
                    "model.onnx + tokenizer.json"
                },
                candle: model.candle,
                rten: model.rten,
            })
        })
        .collect();
    Options { threads, downloads }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::{Scope, SearchField};
    use reference_application::{PdfFilter, SearchSort};

    type Test = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn custom_profiles_have_no_download_and_rust_presets_use_the_pinned_source() -> Test {
        let available = options();
        assert!(available.downloads[4].is_none());
        let rten = available.downloads[Model::STANDARD]
            .as_ref()
            .ok_or("RTen")?;
        assert!(rten.rten && rten.url.ends_with("/onnx"));
        assert!(rten.files.contains("qint8"));
        let candle = available.downloads[5].as_ref().ok_or("Candle")?;
        assert!(candle.candle && !candle.url.ends_with("/onnx"));
        assert!(candle.files.contains("safetensors"));
        assert!(available.threads.iter().all(|n| (1..=64).contains(n)));
        Ok(())
    }

    #[test]
    fn maintenance_requires_current_approvals_and_respects_cancellation() -> Test {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("library");
        drop(reference_storage::SqliteStore::open(&path)?);
        let (inputs, shown) = load(&path);
        let shown = shown?;
        assert_eq!(inputs.choice, Model::STANDARD);
        assert_eq!(inputs.batch, 1);
        assert!(!inputs.automatic);
        let queued = std::cell::Cell::new(false);
        let execute = |step, stopped| {
            Request {
                path: path.clone(),
                query: Query {
                    field: SearchField::Title,
                    term: String::new(),
                    scope: Scope::All,
                    pdf: PdfFilter::All,
                    sort: SearchSort::YearDescending,
                    offset: 0,
                    limit: 1,
                    generation: 0,
                },
                shown: Some(shown.clone()),
                step,
                selection: inputs.clone(),
                trial: None,
                cleanup: None,
            }
            .run_with(
                &AtomicBool::new(stopped),
                &renderer::Indexing::default(),
                |_, _| {},
                |_, _| queued.set(true),
            )
        };
        for action in [Step::Install, Step::Discard] {
            assert!(matches!(execute(action, false), Err(Error::TrialRequired)));
        }
        assert!(matches!(
            execute(Step::Prune, false),
            Err(Error::Index(Failure::Stale))
        ));
        assert!(matches!(
            execute(Step::Retry, false),
            Err(Error::Index(Failure::NoModel))
        ));
        for action in [Step::Retry, Step::Clear, Step::Disable] {
            assert!(matches!(
                execute(action, true),
                Err(Error::Index(Failure::Stopped))
            ));
        }
        assert!(!queued.get());
        assert!(matches!(
            execute(Step::Disable, false),
            Ok(Update::Done(Completion::Saved, Ok(_)))
        ));
        assert!(matches!(
            execute(Step::Clear, false),
            Err(Error::Index(Failure::Stale))
        ));
        Ok(())
    }

    #[test]
    fn only_standard_rten_limits_the_batch() -> Result<(), String> {
        let mut values = Inputs {
            choice: Model::STANDARD,
            path: std::env::temp_dir(),
            threads: 2,
            batch: 8,
            automatic: false,
            pdf: false,
        };
        let model = values.resolve()?;
        assert!(model.rten);
        assert_eq!(model.batch, 1);
        values.choice = 0;
        let ort = values.resolve()?;
        assert!(!ort.rten);
        assert_eq!(ort.preset_index(), Some(0));
        assert_eq!(ort.batch, 8);
        Ok(())
    }

    #[test]
    fn changing_batch_or_source_invalidates_the_previous_trial() {
        let original = Inputs {
            choice: 0,
            path: PathBuf::from("files"),
            threads: 1,
            batch: 1,
            automatic: false,
            pdf: false,
        };
        assert_ne!(
            original,
            Inputs {
                batch: 2,
                ..original.clone()
            }
        );
        assert_ne!(
            original,
            Inputs {
                pdf: true,
                ..original.clone()
            }
        );
        assert_ne!(
            original,
            Inputs {
                choice: 1,
                ..original.clone()
            }
        );
    }
}
