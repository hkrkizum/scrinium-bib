//! A picker and a direct path both operate on a copy of the dialog draft.
use std::path::PathBuf;

use gpui::{Context, Div, PathPromptOptions, Window, div, prelude::*};
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex, input::Input, v_flex};

use super::{Panel, button, label, note, storage};
use crate::config;

impl Panel {
    pub(super) fn files(&self, locked: bool, cx: &Context<Self>) -> Div {
        v_flex()
            .gap_1()
            .child(
                h_flex()
                    .gap_2()
                    .child(label("transfer"))
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.path)
                                .small()
                                .cleanable(true)
                                .aria_label(label("path")),
                        ),
                    )
                    .children([("import", false), ("export", true)].map(|(name, export)| {
                        button(name).disabled(locked).on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.choose(export, window, cx);
                            },
                        ))
                    })),
            )
            .child(note("header"))
    }

    fn choose(&mut self, export: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.dirty(cx) || self.composing(cx) {
            return;
        }
        let value = self.path.read(cx).value();
        if !value.trim().is_empty() {
            self.transfer(PathBuf::from(value.trim()), export, window, cx);
            return;
        }
        let save =
            export.then(|| cx.prompt_for_new_path(&config::config_dir(), Some("journals.tsv")));
        let open = (!export).then(|| {
            cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some(label("transfer").into()),
            })
        });
        self.busy = true;
        self.feedback = None;
        cx.notify();
        cx.spawn_in(window, async move |panel, cx| {
            let choice = if let Some(save) = save {
                save.await
                    .map(|result| result.map(|p| p.map(|path| vec![path])))
            } else if let Some(open) = open {
                open.await
            } else {
                return;
            };
            // Ignore a picker that finished after this dialog was dismissed.
            let _ = panel.update_in(cx, |this, window, cx| {
                this.busy = false;
                match choice {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.into_iter().next() {
                            this.transfer(path, export, window, cx);
                        }
                    }
                    Ok(Ok(None)) => {}
                    _ => this.feedback = Some((label("picker").into(), true)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn transfer(
        &mut self,
        path: PathBuf,
        export: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !config::absolute(&path) {
            self.feedback = Some((label("bad-path").into(), true));
            cx.notify();
            return;
        }
        self.busy = true;
        self.feedback = None;
        cx.notify();
        let mut draft = self.draft.clone();
        let task = cx.background_spawn(async move {
            if export {
                storage::export(&path, &draft)?;
                return Ok(None);
            }
            let before = draft.entries.len();
            let replaced = draft.merge(storage::import(&path)?)?;
            let added = draft.entries.len() - before;
            Ok(Some((draft, added, replaced)))
        });
        cx.spawn_in(window, async move |panel, cx| {
            let result: super::super::Result<_> = task.await;
            // A closed dialog has no draft to update.
            let _ = panel.update_in(cx, |this, window, cx| {
                this.busy = false;
                this.feedback = Some(match result {
                    Ok(None) => (label("exported").into(), false),
                    Ok(Some((draft, added, replaced))) => {
                        this.draft = draft;
                        // The imported batch may have updated the selected row.
                        this.edit(None, None, window, cx);
                        (
                            format!(
                                "{} {}   {} {}   {}",
                                label("added"),
                                added,
                                label("replaced"),
                                replaced,
                                label("staged")
                            ),
                            false,
                        )
                    }
                    Err(key) => (label(key).into(), true),
                });
                cx.notify();
            });
        })
        .detach();
    }
}
