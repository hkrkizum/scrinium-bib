use super::*;
use crate::projects::panel::button;
use gpui::{Context, Entity, PathPromptOptions, Window, div, prelude::*, px};
use gpui_kit::component::{
    Disableable as _, WindowExt as _,
    button::ButtonVariants as _,
    h_flex,
    input::{Input, InputState},
    v_flex,
};

struct Dialog {
    owner: Entity<LibraryView>,
    project: store::Project,
    file: Entity<InputState>,
    chapters: Vec<PathBuf>,
    busy: bool,
    status: String,
    comparison: Option<Comparison>,
}

impl LibraryView {
    pub(in crate::projects) fn record_button(
        &self,
        p: &store::Project,
        disabled: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let project = p.clone();
        button("record-title")
            .disabled(disabled)
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.writing.busy() || window.has_active_dialog(cx) {
                    return;
                }
                let owner = cx.entity();
                let file =
                    cx.new(|cx| InputState::new(window, cx).placeholder(label("record-filename")));
                let form = cx.new(|cx| {
                    cx.subscribe(&file, |this: &mut Dialog, _, event, cx| {
                        if matches!(event, gpui_kit::component::input::InputEvent::Change) {
                            this.comparison = None;
                            this.status.clear();
                            cx.notify();
                        }
                    })
                    .detach();
                    Dialog {
                        owner,
                        project: project.clone(),
                        file,
                        chapters: Vec::new(),
                        busy: false,
                        status: String::new(),
                        comparison: None,
                    }
                });
                window.open_dialog(cx, move |dialog, window, _| {
                    dialog
                        .title(label("record-title"))
                        .centered()
                        .w(px(f32::from(window.viewport_size().width)
                            .clamp(330., 650.)
                            - 26.))
                        .on_ok(|_, _, _| false)
                        .child(form.clone())
                });
            }))
    }
}

impl Dialog {
    fn pick(&mut self, save: bool, chapters: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.comparison = None;
        self.status.clear();
        cx.notify();
        if save {
            let folder = self.project.path.parent().unwrap_or(Path::new("."));
            let picker = cx.prompt_for_new_path(folder, Some("scrinium-project.json"));
            cx.spawn_in(window, async move |view, cx| {
                let choice = picker.await;
                let _ = view.update_in(cx, |this, window, cx| {
                    this.busy = false;
                    match choice {
                        Ok(Ok(Some(path))) => this.select_file(path, window, cx),
                        Ok(Ok(None)) => {}
                        _ => this.status = label("record-filename").into(),
                    }
                    cx.notify();
                });
            })
            .detach();
            return;
        }
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: chapters,
            prompt: Some(
                label(if chapters {
                    "manuscript-source"
                } else {
                    "record-load"
                })
                .into(),
            ),
        });
        cx.spawn_in(window, async move |view, cx| {
            let choice = picker.await;
            let _ = view.update_in(cx, |this, window, cx| {
                this.busy = false;
                match choice {
                    Ok(Ok(Some(paths))) if chapters => this.chapters = paths,
                    Ok(Ok(Some(mut paths))) if paths.len() == 1 => {
                        this.select_file(paths.remove(0), window, cx)
                    }
                    Ok(Ok(None)) => {}
                    _ => this.status = label("record-filename").into(),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn select_file(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(s) = path.to_str() {
            self.file
                .update(cx, |f, cx| f.set_value(s.to_owned(), window, cx));
        } else {
            self.status = label(BAD).into();
        }
    }

    fn run(&mut self, save: bool, cx: &mut Context<Self>) {
        if self.busy || self.file.read(cx).is_composing() {
            return;
        }
        let path = PathBuf::from(self.file.read(cx).value().as_str().trim());
        let main = self.owner.read(cx);
        if main.writing.displayed() != Some(&self.project) || main.writing.busy() {
            self.status = label(CHANGED).into();
            cx.notify();
            return;
        }
        let db = main.database.clone();
        let prefs = &main.prefs.library;
        let style = Style {
            id: prefs.style_id.clone(),
            revision: prefs.style_revision.clone(),
            locale: prefs.style_locale.clone(),
        };
        let p = self.project.clone();
        let files = self.chapters.clone();
        self.busy = true;
        self.status.clear();
        self.comparison = None;
        cx.notify();
        let job = cx.background_spawn(async move {
            if save {
                capture(&db, &p, style, &files, false)?.save(&path)?;
                Ok(None)
            } else {
                compare(&db, &p, style, &files, &path).map(Some)
            }
        });
        cx.spawn(async move |view, cx| {
            let result = job.await;
            let _ = view.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Err(key) => this.status = label(key).into(),
                    Ok(None) => this.status = label("record-saved").into(),
                    Ok(Some(report)) => {
                        this.status = report.report.clone();
                        this.comparison = Some(report);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.owner.read(cx).writing.displayed() != Some(&self.project) {
            return;
        }
        let Some(review) = self.comparison.take() else {
            return;
        };
        window.close_dialog(cx);
        self.owner.update(cx, |main, cx| {
            main.review_record(
                self.project.clone(),
                (review.path, review.seal),
                review.candidates,
                window,
                cx,
            )
        });
    }
}

impl Render for Dialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let enabled = self
            .comparison
            .as_ref()
            .is_some_and(|r| !r.candidates.is_empty());
        v_flex()
            .w_full()
            .text_size(px(14.))
            .gap_2()
            .child(
                div()
                    .id("record-summary")
                    .max_h(px(f32::from(window.viewport_size().height) * 0.35))
                    .overflow_y_scroll()
                    .child(
                        v_flex()
                            .w_full()
                            .gap_1()
                            .child(self.project.name.clone())
                            .child(label("record-info"))
                            .child(label("record-location"))
                            .child(label("record-privacy"))
                            .when(!self.status.is_empty(), |v| {
                                v.child(gpui_kit::base::SelectableText::new(
                                    "record-diff",
                                    self.status.clone(),
                                ))
                            }),
                    ),
            )
            .when(!self.project.is_manuscript(), |v| {
                v.child(
                    h_flex()
                        .gap_1()
                        .child(
                            button("manuscript-source").disabled(self.busy).on_click(
                                cx.listener(|this, _, w, cx| this.pick(false, true, w, cx)),
                            ),
                        )
                        .child(format!(
                            "{}  {}",
                            label("record-selected"),
                            self.chapters.len()
                        )),
                )
            })
            .child(Input::new(&self.file).disabled(self.busy))
            .child(
                h_flex()
                    .gap_1()
                    .flex_wrap()
                    .child(
                        button("record-new")
                            .disabled(self.busy)
                            .on_click(cx.listener(|this, _, w, cx| this.pick(true, false, w, cx))),
                    )
                    .child(
                        button("record-open")
                            .disabled(self.busy)
                            .on_click(cx.listener(|this, _, w, cx| this.pick(false, false, w, cx))),
                    ),
            )
            .child(
                h_flex()
                    .gap_1()
                    .flex_wrap()
                    .child(
                        button("record-save")
                            .disabled(self.busy)
                            .on_click(cx.listener(|this, _, _, cx| this.run(true, cx))),
                    )
                    .child(
                        button("record-load")
                            .disabled(self.busy)
                            .on_click(cx.listener(|this, _, _, cx| this.run(false, cx))),
                    ),
            )
            .child(
                h_flex()
                    .gap_1()
                    .flex_wrap()
                    .when(self.busy, |v| v.child(label("record-busy")))
                    .when(enabled, |v| {
                        v.child(
                            button("record-plan")
                                .primary()
                                .on_click(cx.listener(|this, _, w, cx| this.review(w, cx))),
                        )
                    })
                    .child(button("manuscript-close").on_click(|_, w, cx| w.close_dialog(cx))),
            )
    }
}
