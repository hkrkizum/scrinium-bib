//! Per-library model selection. Test local weights before changing the active index.
use super::*;
use crate::services::semantic::{self, Model, Probe};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Debug, PartialEq, Eq)]
struct Inputs {
    choice: usize,
    path: PathBuf,
    threads: usize,
    batch: usize,
    automatic: bool,
    pdf: bool,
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
struct Preview {
    inputs: Inputs,
    model: Model,
    probe: Probe,
}

pub(super) struct Panel {
    choice: usize,
    automatic: bool,
    pdf: bool,
    active: String,
    shown: Option<Arc<semantic::Settings>>,
    loading: bool,
    unavailable: bool,
    preview: Option<Preview>,
    cleanup: Option<Arc<semantic::Cleanup>>,
    confirm: bool,
    running: String,
}

impl Default for Panel {
    fn default() -> Self {
        Self {
            choice: Model::STANDARD,
            automatic: false,
            pdf: false,
            active: String::new(),
            shown: None,
            loading: false,
            unavailable: false,
            preview: None,
            cleanup: None,
            confirm: false,
            running: String::new(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Try,
    Install,
    Disable,
    Clear,
    Discard,
    Inspect,
    Prune,
    Retry,
}

enum Update {
    Preview(Box<Preview>),
    Cleanup(semantic::Cleanup),
    Done(String, Result<Arc<semantic::Settings>, String>),
}

fn read_settings(path: &std::path::Path) -> Result<Arc<semantic::Settings>, String> {
    semantic::settings(path)
        .map(Arc::new)
        .map_err(indexing::explain)
}

impl Desk {
    pub(super) fn model_settings(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.form(
            Mode::Models(Box::new(Panel {
                loading: true,
                ..Default::default()
            })),
            &["", "1", "1"],
            w,
            cx,
        );
        let field = self.inputs[0].clone();
        let path = self.path.clone();
        let task = cx.background_spawn(async move {
            let mut panel = Panel::default();
            let mut path_text = String::new();
            let mut threads = semantic::jobs::Budget::Balanced.current().to_string();
            let mut batch = "1".to_owned();
            let current = read_settings(&path);
            panel.shown = current.as_ref().ok().cloned();
            if let Some(m) = panel.shown.as_ref().and_then(|s| s.model.as_ref()) {
                panel.automatic = m.automatic;
                panel.pdf = m.include_pdf;
                panel.active = m.label();
                if let Some(base) = m.model.parent() {
                    let preset = m.preset_index();
                    panel.choice = preset.unwrap_or(4);
                    if preset.is_some() {
                        path_text = base.display().to_string();
                    }
                }
                threads = m.threads.to_string();
                batch = m.batch.to_string();
            }
            panel.unavailable = current.is_err();
            (panel, [path_text, threads, batch], current.err())
        });
        cx.spawn_in(w, async move |desk, cx| {
            let (panel, values, error) = task.await;
            // A late read cannot replace another form, even a reopened model panel.
            let _ = desk.update_in(cx, |d, w, cx| {
                if d.inputs.first() != Some(&field) || !matches!(d.mode, Mode::Models(_)) {
                    return;
                }
                d.mode = Mode::Models(Box::new(panel));
                for (input, value) in d.inputs.iter().zip(values) {
                    input.update(cx, |i, cx| i.set_value(value, w, cx));
                }
                if let Some(e) = error {
                    d.fail(&e, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn model_picker(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Mode::Models(panel) = &self.mode else {
            return;
        };
        let files = panel.choice == 4;
        let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
            files,
            directories: !files,
            multiple: false,
            prompt: Some(t("model-pick").into()),
        });
        let field = self.inputs[0].clone();
        cx.spawn_in(w, async move |desk, cx| {
            let picked = picker.await;
            // Ignore a late picker result once the user has left this form.
            let _ = desk.update_in(cx, |d, w, cx| {
                if d.inputs.first() != Some(&field) || d.search.stop.is_some() {
                    return;
                }
                match picked {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.first().and_then(|p| p.to_str()) {
                            field.update(cx, |i, cx| i.set_value(path.to_owned(), w, cx));
                            cx.notify();
                        }
                    }
                    Ok(Ok(None)) => {}
                    _ => d.fail(t("model-manual"), cx),
                }
            });
        })
        .detach();
    }

    fn change_model(&mut self, step: Step, cx: &mut Context<Self>) {
        if self.search.stop.is_some() {
            return;
        }
        if self.chosen_ids(cx).is_none() {
            return self.fail(t("library-changed"), cx);
        }
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let query = owner.read(cx).query.clone();
        let Mode::Models(panel) = &self.mode else {
            return;
        };
        let Some(shown) = panel.shown.clone() else {
            return self.fail(t("stale"), cx);
        };
        let cleanup = panel.cleanup.clone();
        if step == Step::Prune && cleanup.is_none() {
            return self.fail(t("stale"), cx);
        }
        let selection = panel.inputs(self, cx);
        let checked = panel
            .preview
            .as_ref()
            .filter(|p| p.inputs == selection)
            .map(|p| p.model.clone());
        if matches!(step, Step::Install | Step::Discard) && checked.is_none() {
            return self.fail(t("model-first"), cx);
        }
        let path = self.path.clone();
        let stop = Arc::new(AtomicBool::new(false));
        self.search.stop = Some(stop.clone());
        self.error.clear();
        self.data.message.clear();
        if let Mode::Models(p) = &mut self.mode {
            if step == Step::Try {
                p.preview = None;
            }
            p.cleanup = None;
            p.running = t("busy").into();
            p.confirm = false;
        }
        let (tx, rx) = async_channel::bounded(1);
        let task = cx.background_spawn(async move {
            let _priority = semantic::jobs::foreground();
            let done = |message| Update::Done(message, read_settings(&path));
            let change = match step {
                Step::Retry => {
                    crate::ui::schedule_index(&path, semantic::jobs::Change::Reconcile(0));
                    return Ok(done(t("index-queued").into()));
                }
                Step::Inspect | Step::Prune => {
                    let ids = semantic::literal::resolve(&path, &query, None, false)
                        .map_err(indexing::explain)?;
                    let approved = if step == Step::Prune {
                        cleanup.as_deref()
                    } else {
                        None
                    };
                    let plan = semantic::inspect(&path, &shown, &ids, &stop, approved)
                        .map_err(indexing::explain)?;
                    if step == Step::Inspect {
                        return Ok(Update::Cleanup(plan));
                    }
                    return Ok(done(format!("{}  {}", t("index-pruned"), plan.count())));
                }
                Step::Disable => semantic::Change::Disable,
                Step::Clear => semantic::Change::Clear,
                Step::Discard => {
                    semantic::Change::Discard(checked.ok_or(t("model-first"))?.generation()?)
                }
                Step::Try | Step::Install => {
                    let ids = semantic::literal::resolve(&path, &query, None, false)
                        .map_err(indexing::explain)?;
                    let m = selection.resolve()?;
                    if step == Step::Try {
                        let probe = semantic::prepare(&path, &m, &ids, selection.pdf, &stop)
                            .map_err(indexing::explain)?;
                        return Ok(Update::Preview(Box::new(Preview {
                            inputs: selection,
                            model: m,
                            probe,
                        })));
                    }
                    if checked.as_ref().ok_or(t("model-first"))?.generation()? != m.generation()? {
                        return Err(t("model-first").into());
                    }
                    let stats = semantic::install(
                        &path,
                        &shown,
                        &m,
                        &ids,
                        selection.pdf,
                        &stop,
                        |n, total| {
                            // The renderer can skip progress updates between frames.
                            let _ = tx.try_send(indexing::progress(n, total));
                        },
                    )
                    .map_err(indexing::explain)?;
                    return Ok(done(format!(
                        "{}  {}  {} / {}",
                        t("saved"),
                        t("reuse"),
                        stats.reused,
                        stats.total
                    )));
                }
            };
            semantic::change(&path, &shown, change).map_err(indexing::explain)?;
            Ok::<_, String>(done(t("saved").into()))
        });
        cx.spawn(async move |desk, cx| {
            while let Ok(label) = rx.recv().await {
                if desk
                    .update(cx, |d, cx| {
                        if let Mode::Models(panel) = &mut d.mode {
                            panel.running = label;
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    return;
                }
            }
            let result = task.await;
            // The window may close while the worker is terminating.
            let _ = desk.update(cx, |d, cx| {
                let interrupted = d
                    .search
                    .stop
                    .take()
                    .is_some_and(|stop| stop.load(Ordering::Acquire));
                let Mode::Models(panel) = &mut d.mode else {
                    return;
                };
                match result {
                    Err(_) if interrupted => d.error = t("model-stopped").into(),
                    Err(e) => d.error = e,
                    Ok(Update::Cleanup(plan)) => panel.cleanup = Some(Arc::new(plan)),
                    Ok(Update::Preview(p)) => panel.preview = Some(*p),
                    Ok(Update::Done(msg, current)) => {
                        panel.preview = None;
                        d.data.message = msg;
                        panel.unavailable = current.is_err();
                        match current {
                            Ok(next) => {
                                panel.active =
                                    next.model.as_ref().map(Model::label).unwrap_or_default();
                                panel.shown = Some(next);
                            }
                            Err(e) => {
                                panel.shown = None;
                                d.error = e;
                            }
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

impl Panel {
    fn inputs(&self, d: &Desk, cx: &App) -> Inputs {
        Inputs {
            choice: self.choice,
            path: d.value(0, cx).into(),
            threads: d.value(1, cx).parse().unwrap_or_default(),
            batch: d.value(2, cx).parse().unwrap_or_default(),
            automatic: self.automatic,
            pdf: self.pdf,
        }
    }
    pub(super) fn render(&self, d: &Desk, cx: &Context<Desk>) -> Div {
        if self.loading {
            return v_flex()
                .gap_2()
                .child(heading(t("models")))
                .child(muted(t("busy")))
                .child(back(cx));
        }
        let active = if self.unavailable {
            t("model-unknown")
        } else if self.active.is_empty() {
            t("model-none")
        } else {
            &self.active
        };
        let mut panel = v_flex()
            .gap_2()
            .child(heading(t("models")))
            .child(muted(format!("{}  {active}", t("model-active"))));
        if d.search.stop.is_some() {
            return panel
                .child(muted(self.running.clone()))
                .child(h_flex().child(button("stop", t("stop"), cx, |d, _, _| {
                    d.search.stop();
                })));
        }
        if self.confirm {
            return panel.child(muted(t("model-clear-hint"))).child(
                h_flex()
                    .gap_2()
                    .child(
                        button("yes", t("model-clear"), cx, |d, _, cx| {
                            d.change_model(Step::Clear, cx)
                        })
                        .danger(),
                    )
                    .child(button("no", t("cancel"), cx, |d, _, cx| {
                        if let Mode::Models(p) = &mut d.mode {
                            p.confirm = false;
                        }
                        cx.notify();
                    })),
            );
        }
        let mut row = h_flex().gap_1().flex_wrap();
        for (i, name) in [
            (Model::STANDARD, t("model-standard")),
            (5, "Candle E5 small FP32"),
            (0, "ORT E5 small INT8"),
            (1, "ORT E5 small FP32"),
            (2, "ORT E5 base INT8"),
            (3, "ORT E5 base FP32"),
            (4, t("model-local")),
        ] {
            row = row.child(
                button(("preset", i), name, cx, move |d, _, cx| {
                    if let Mode::Models(p) = &mut d.mode {
                        p.choice = i;
                        p.preview = None;
                    }
                    d.error.clear();
                    cx.notify();
                })
                .when(i == self.choice, |b| b.primary()),
            );
        }
        panel = panel.child(row).child(muted(t("model-privacy")));
        if self.choice == 4 {
            panel = panel.child(muted(t("model-contract")));
        } else if let Ok(model) = Model::preset(self.choice, std::path::Path::new("")) {
            let files = if model.candle {
                panel = panel.child(muted(t("model-candle")));
                "model.safetensors + tokenizer.json"
            } else {
                if model.rten {
                    panel = panel.child(muted(t("model-rten")));
                } else {
                    let resource = [
                        "129 MiB / 669 MiB",
                        "465 MiB / 1,671 MiB",
                        "282 MiB / 1,124 MiB",
                        "1,075 MiB / 3,510 MiB",
                    ][self.choice];
                    panel = panel
                        .child(muted(format!("{}   {resource}", t("model-info"))))
                        .child(muted(t("model-cpu")));
                }
                if model.precision == "int8" {
                    "model_qint8_avx512_vnni.onnx + tokenizer.json"
                } else {
                    "model.onnx + tokenizer.json"
                }
            };
            let folder = if model.candle { "" } else { "/onnx" };
            let url = format!(
                "https://huggingface.co/{}/tree/{}{folder}",
                model.name, model.revision
            );
            panel = panel.child(
                h_flex()
                    .gap_2()
                    .child(button("source", t("model-source"), cx, move |_, _, cx| {
                        cx.open_url(&url)
                    }))
                    .child(muted(files)),
            );
        }
        panel = panel
            .child(
                h_flex()
                    .gap_2()
                    .items_end()
                    .child(div().flex_1().min_w_0().child(d.input(
                        0,
                        if self.choice == 4 {
                            "model-toml"
                        } else {
                            "model-folder"
                        },
                    )))
                    .child(button("choose", t("model-pick"), cx, |d, w, cx| {
                        d.model_picker(w, cx)
                    })),
            )
            .child(
                h_flex()
                    .gap_2()
                    .items_end()
                    .child(div().w(px(165.)).child(d.input(1, "model-threads")))
                    .when(self.choice != Model::STANDARD, |row| {
                        row.child(div().w(px(165.)).child(d.input(2, "model-batch")))
                    })
                    .child(
                        button("pdf", t("model-pdf"), cx, |d, _, cx| {
                            if let Mode::Models(p) = &mut d.mode {
                                p.pdf = !p.pdf;
                                p.preview = None;
                            }
                            cx.notify();
                        })
                        .when(self.pdf, |b| b.primary()),
                    ),
            )
            .child(muted(t("model-keep")));
        use crate::services::semantic::jobs::Budget;
        let mut limits = h_flex().gap_1().flex_wrap();
        for (key, budget) in [
            ("model-writing", Budget::Writing),
            ("model-balanced", Budget::Balanced),
            ("model-burst", Budget::Burst),
        ] {
            let n = budget.current();
            limits = limits.child(button(
                key,
                format!("{} ({n})", t(key)),
                cx,
                move |d, w, cx| {
                    d.inputs[1].update(cx, |i, cx| i.set_value(n.to_string(), w, cx));
                    if let Mode::Models(p) = &mut d.mode {
                        p.preview = None;
                    }
                    cx.notify();
                },
            ));
        }
        panel = panel
            .child(
                limits.child(
                    button("auto-index", t("model-auto"), cx, |d, _, cx| {
                        if let Mode::Models(p) = &mut d.mode {
                            p.automatic = !p.automatic;
                            p.preview = None;
                        }
                        cx.notify();
                    })
                    .when(self.automatic, |b| b.primary()),
                ),
            )
            .child(muted(t("model-auto-help")));
        let checked = self
            .preview
            .as_ref()
            .filter(|p| p.inputs == self.inputs(d, cx));
        if let Some(preview) = checked {
            let p = &preview.probe;
            let peak = if p.peak == 0 {
                t("model-unknown").to_owned()
            } else {
                format!("{} MiB", p.peak)
            };
            panel = panel
                .child(muted(preview.model.label()))
                .child(muted(format!(
                    "{} {}  / PDF {}   {} {:.2} MiB   {} {} ms   RSS {peak}",
                    t("model-docs"),
                    p.count - p.pages,
                    p.pages,
                    t("model-space"),
                    p.bytes as f64 / 1048576.,
                    t("model-time"),
                    p.millis
                )));
            if let Some((count, bytes)) = p.retained {
                panel = panel.child(muted(format!(
                    "{}  {} ({:.2} MiB)",
                    t("index-trial"),
                    count,
                    bytes as f64 / 1048576.
                )));
            }
        }
        panel
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        button("try", t("model-try"), cx, |d, _, cx| {
                            d.change_model(Step::Try, cx)
                        })
                        .when(checked.is_none(), |b| b.primary()),
                    )
                    .child(
                        button("install", t("model-install"), cx, |d, _, cx| {
                            d.change_model(Step::Install, cx)
                        })
                        .disabled(checked.is_none())
                        .when(checked.is_some(), |b| b.primary()),
                    )
                    .child(
                        button("off", t("model-none"), cx, |d, _, cx| {
                            d.change_model(Step::Disable, cx)
                        })
                        .disabled(self.active.is_empty()),
                    )
                    .child(button("to-search", t("find"), cx, |d, w, cx| {
                        d.lookup(w, cx)
                    }))
                    .child(back(cx)),
            )
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(button(
                        "reload-settings",
                        t("model-reload"),
                        cx,
                        |d, w, cx| d.model_settings(w, cx),
                    ))
                    .child(
                        button("discard", t("model-discard"), cx, |d, _, cx| {
                            d.change_model(Step::Discard, cx)
                        })
                        .disabled(checked.is_none()),
                    )
                    .child(
                        button("erase", t("model-clear"), cx, |d, _, cx| {
                            if let Mode::Models(p) = &mut d.mode {
                                p.confirm = true;
                            }
                            cx.notify();
                        })
                        .ghost(),
                    ),
            )
            .when_some(self.shown.as_deref(), |panel, shown| {
                let usage = &shown.usage;
                let status = if !usage.pending {
                    t("index-idle")
                } else {
                    match usage.failure.as_str() {
                        "" => t("index-pending"),
                        "model" => t("index-model-error"),
                        "database" | "space" => t("index-storage-error"),
                        _ => t("index-retry-error"),
                    }
                };
                let mut details = v_flex().gap_1().child(muted(format!(
                    "{}  {} ({:.2} MiB)  /  {}  {} ({:.2} MiB)",
                    t("index-active"),
                    usage.active,
                    usage.active_bytes as f64 / 1048576.,
                    t("index-retained"),
                    usage.retained,
                    usage.retained_bytes as f64 / 1048576.
                )));
                if shown.model.as_ref().is_some_and(|m| m.automatic) {
                    details = details.child(muted(status));
                }
                let mut controls = h_flex().gap_2().flex_wrap();
                if shown.model.is_some() {
                    controls = controls.child(button(
                        "inspect-index",
                        t("index-check"),
                        cx,
                        |d, _, cx| {
                            d.change_model(Step::Inspect, cx);
                        },
                    ));
                }
                if shown.model.as_ref().is_some_and(|m| m.automatic) {
                    controls =
                        controls.child(button("retry-index", t("index-retry"), cx, |d, _, cx| {
                            d.change_model(Step::Retry, cx);
                        }));
                }
                if let Some(plan) = &self.cleanup {
                    details = details.child(muted(format!(
                        "{}  {} ({:.2} MiB)",
                        t("index-old"),
                        plan.count(),
                        plan.bytes() as f64 / 1048576.
                    )));
                    if plan.count() > 0 {
                        controls = controls.child(
                            button("prune-index", t("index-prune"), cx, |d, _, cx| {
                                d.change_model(Step::Prune, cx);
                            })
                            .danger(),
                        );
                    }
                }
                panel.child(details.child(controls))
            })
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_library_offers_rten_without_enabling_or_reusing_a_previous_batch() -> Result<(), String>
    {
        let panel = Panel::default();
        assert_eq!(panel.choice, Model::STANDARD);
        assert!(panel.active.is_empty());
        assert!(!panel.automatic);
        let mut values = Inputs {
            choice: panel.choice,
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
