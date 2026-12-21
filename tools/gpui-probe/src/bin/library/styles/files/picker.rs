//! Path selection for CSL batches, portable exports and rendered documents.
use std::path::{Path, PathBuf};

use gpui::{Context, PathPromptOptions, Window, div, prelude::*, px};
use gpui_kit::component::{
    WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Textarea, TextareaState},
};
use reference_citation::Result;

use super::{Job, Manager, Output, invalid};
use crate::label;

/// Resolve one path per line against the active library's directory.
pub(super) fn manual_paths(root: &Path, text: &str, multiple: bool) -> Result<Vec<PathBuf>> {
    let paths: Vec<_> = text
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|p| root.join(p))
        .collect();
    if paths.is_empty()
        || (!multiple && paths.len() != 1)
        || text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\r' | '\n'))
    {
        return Err(invalid("csl-path-invalid"));
    }
    Ok(paths)
}

/// A pending picker and its intended operation, retained across fallback.
#[derive(Clone, Copy)]
pub(super) enum Picker {
    Import,
    Export,
    Save(Output, bool),
}

impl Picker {
    fn name(self) -> Option<&'static str> {
        match self {
            Self::Save(Output::Citation, true) => Some("citation.html"),
            Self::Save(Output::Citation, false) => Some("citation.txt"),
            Self::Save(Output::Bibliography, true) => Some("bibliography.html"),
            Self::Save(Output::Bibliography, false) => Some("bibliography.txt"),
            _ => None,
        }
    }
}

impl Manager {
    /// Request paths from the desktop or use manual input if the picker fails.
    pub(super) fn pick(&mut self, picker: Picker, window: &mut Window, cx: &mut Context<Self>) {
        let directory = self.db.parent().unwrap_or(Path::new("."));
        let import = matches!(picker, Picker::Import);
        let save = picker
            .name()
            .map(|name| cx.prompt_for_new_path(directory, Some(name)));
        let choose = save.is_none().then(|| {
            cx.prompt_for_paths(PathPromptOptions {
                files: import,
                directories: !import,
                multiple: import,
                prompt: Some(
                    label(if import {
                        "csl-pick-import"
                    } else {
                        "csl-pick-export"
                    })
                    .into(),
                ),
            })
        });
        self.busy = true;
        self.status = label("csl-picking").into();
        let generation = self.runtime.generation;
        cx.spawn_in(window, async move |view, cx| {
            let answer = if let Some(save) = save {
                save.await
                    .map(|result| result.map(|path| path.map(|p| vec![p])))
            } else if let Some(choose) = choose {
                choose.await
            } else {
                return;
            };
            // A missing window has no recipient for a path selection.
            let _ = view.update_in(cx, |this, window, cx| {
                if generation != this.runtime.generation {
                    return;
                }
                this.busy = false;
                this.status.clear();
                match answer {
                    Ok(Ok(Some(paths))) => this.chosen(picker, paths, window, cx),
                    Ok(Ok(None)) => (),
                    _ => this.manual(picker, window, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn chosen(
        &mut self,
        picker: Picker,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(first) = paths.first().cloned() else {
            return;
        };
        let job = match picker {
            Picker::Import => Job::Stage(paths),
            Picker::Export => Job::Export(first),
            Picker::Save(output, html) => {
                // The main window can change while the native picker is open.
                if self.stale(cx) {
                    self.status = label("styles-changed").into();
                    return;
                }
                let Some(result) = self.preview.clone() else {
                    return;
                };
                Job::Save(first, output, html, result, !self.sample)
            }
        };
        self.execute(job, window, cx);
    }

    fn manual(&mut self, picker: Picker, window: &mut Window, cx: &mut Context<Self>) {
        let initial = picker
            .name()
            .map(|name| self.db.with_file_name(name))
            .and_then(|p| p.into_os_string().into_string().ok())
            .unwrap_or_default();
        let text = cx.new(|cx| TextareaState::new(window, cx).default_value(initial));
        let owner = cx.entity();
        let generation = self.runtime.generation;
        let hint = label(match picker {
            Picker::Import => "csl-path-import",
            Picker::Export => "csl-path-export",
            Picker::Save(_, _) => "csl-path-save",
        });
        window.open_dialog(cx, move |dialog, _, _| {
            let input = text.clone();
            let owner = owner.clone();
            dialog
                .title(label("csl-path-title"))
                .centered()
                .w(px(620.))
                .overlay_closable(false)
                .child(label("csl-picker-failed"))
                .child(hint)
                .child(Textarea::new(&text).aria_label(hint).h(px(108.)))
                .footer(
                    h_flex()
                        .gap_2()
                        .w_full()
                        .child(div().flex_1())
                        .child(
                            Button::new("csl-path-cancel")
                                .outline()
                                .label(label("cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("csl-path-go")
                                .primary()
                                .label(label("csl-path-go"))
                                .on_click(move |_, window, cx| {
                                    if input.read(cx).is_composing() {
                                        return;
                                    }
                                    let value = input.read(cx).value();
                                    window.close_dialog(cx);
                                    owner.update(cx, |this, cx| {
                                        if this.runtime.generation != generation || this.busy {
                                            return;
                                        }
                                        let root = this.db.parent().unwrap_or(Path::new("."));
                                        match manual_paths(
                                            root,
                                            &value,
                                            matches!(picker, Picker::Import),
                                        ) {
                                            Ok(paths) => this.chosen(picker, paths, window, cx),
                                            Err(err) => this.status = err.to_string(),
                                        }
                                        cx.notify();
                                    });
                                }),
                        ),
                )
        });
    }
}
