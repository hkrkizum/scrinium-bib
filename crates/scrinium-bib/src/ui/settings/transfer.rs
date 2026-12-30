//! Keep path prompts and settings file transfers separate from persistence on Save.

use crate::ui::theme::rgb;
use gpui::{Context, Div, PathPromptOptions, Window, div, prelude::*, px};
use gpui_kit::component::{Sizable as _, button::Button, h_flex, input::Input};
use std::{io, path::PathBuf};

use super::{
    ACCENT, ERROR, MUTED, Preferences, Settings,
    draft::Field,
    pages::{heading, hint, rule},
};
use crate::ui::{config, label};

impl Settings {
    pub(super) fn transfer_page(&self, body: Div, cx: &Context<Self>) -> Div {
        let directory = config::config_dir();
        body.child(heading("prefs-config"))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(13.))
                            .text_color(rgb(MUTED))
                            .child(directory.display().to_string()),
                    )
                    .child(
                        Button::new("prefs-reveal")
                            .small()
                            .outline()
                            .label(label("prefs-reveal"))
                            .on_click(move |_, _, cx| cx.open_with_system(&directory)),
                    ),
            )
            .child(rule())
            .child(heading("prefs-exchange"))
            .child(hint("prefs-exchange-hint"))
            .child(
                Input::new(&self.file)
                    .small()
                    .cleanable(true)
                    .aria_label(label("prefs-exchange-path")),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("prefs-import")
                            .outline()
                            .small()
                            .label(label("prefs-import"))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.transfer(false, window, cx)),
                            ),
                    )
                    .child(
                        Button::new("prefs-export")
                            .outline()
                            .small()
                            .label(label("prefs-export"))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.transfer(true, window, cx)),
                            ),
                    ),
            )
            .child(hint("prefs-exclusions"))
            .child(rule())
            .child(
                h_flex().child(
                    Button::new("prefs-restore")
                        .small()
                        .outline()
                        .label(label("prefs-restore"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.replace(this.original.clone(), "prefs-restored", window, cx);
                        })),
                ),
            )
    }

    pub(super) fn choose_folder(
        &mut self,
        field: Field,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.busy && !self.composing(cx) {
            self.choose(Some(field), window, cx);
        }
    }

    fn choose(&mut self, folder: Option<Field>, window: &mut Window, cx: &mut Context<Self>) {
        let pending = cx.prompt_for_paths(PathPromptOptions {
            files: folder.is_none(),
            directories: folder.is_some(),
            multiple: false,
            prompt: Some(
                label(if folder.is_some() {
                    "prefs-browse"
                } else {
                    "prefs-import"
                })
                .into(),
            ),
        });
        self.busy = true;
        self.changed(cx);
        cx.spawn_in(window, async move |panel, cx| {
            let answer = pending.await;
            // A picker closed with the window must not change another library.
            let _ = panel.update_in(cx, |this, window, cx| {
                this.busy = false;
                cx.notify();
                match answer {
                    Ok(Ok(Some(paths))) => {
                        let Some(path) = paths.into_iter().next() else {
                            return;
                        };
                        if let Some(field) = folder {
                            if let Some(value) = path.to_str().filter(|_| config::absolute(&path)) {
                                this.form.fields[&field].update(cx, |input, cx| {
                                    input.set_value(value.to_owned(), window, cx)
                                });
                            } else {
                                this.message = Some(("prefs-path-error", ERROR));
                            }
                        } else {
                            this.run_transfer(path, None, window, cx);
                        }
                    }
                    Ok(Ok(None)) => {}
                    _ => this.message = Some(("prefs-picker-error", ERROR)),
                }
            });
        })
        .detach();
    }

    fn transfer(&mut self, export: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.composing(cx) {
            return;
        }
        let prefs = if export {
            let Some(prefs) = self.checked(cx) else {
                return;
            };
            Some(prefs)
        } else {
            None
        };
        let path = self.file.read(cx).value();
        if !path.is_empty() {
            self.run_transfer(PathBuf::from(path.as_ref()), prefs, window, cx);
        } else if !export {
            self.choose(None, window, cx);
        } else {
            let pending = cx.prompt_for_new_path(&config::config_dir(), Some("preferences.toml"));
            self.busy = true;
            self.changed(cx);
            cx.spawn_in(window, async move |panel, cx| {
                let answer = pending.await;
                // Closing before the path is confirmed cancels the operation.
                let _ = panel.update_in(cx, |this, window, cx| {
                    this.busy = false;
                    match answer {
                        Ok(Ok(Some(path))) => this.run_transfer(path, prefs, window, cx),
                        Ok(Ok(None)) => {}
                        _ => this.message = Some(("prefs-picker-error", ERROR)),
                    }
                    cx.notify();
                });
            })
            .detach();
        }
    }

    fn run_transfer(
        &mut self,
        path: PathBuf,
        export: Option<Preferences>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !config::absolute(&path) {
            self.message = Some(("prefs-path-error", ERROR));
            cx.notify();
            return;
        }
        let writing = export.is_some();
        self.busy = true;
        self.changed(cx);
        let task = cx.background_spawn(async move {
            match export {
                Some(prefs) => config::export(&path, &prefs).map(|()| None),
                None => config::import(&path).map(Some),
            }
        });
        cx.spawn_in(window, async move |panel, cx| {
            let result = task.await;
            // A completed export needs no feedback once its window is gone.
            let _ = panel.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(Some(prefs)) => this.replace(prefs, "prefs-imported", window, cx),
                    Ok(None) => this.message = Some(("prefs-exported", ACCENT)),
                    Err(err) => {
                        let key = if !writing {
                            "prefs-read-failed"
                        } else if err.kind() == io::ErrorKind::AlreadyExists {
                            "prefs-exists"
                        } else {
                            "prefs-export-failed"
                        };
                        this.message = Some((key, ERROR));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}
