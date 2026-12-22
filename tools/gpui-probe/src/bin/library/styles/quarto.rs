//! Review an immutable public bibliography before publishing a new file.
#[cfg(test)]
mod tests;
use super::{Manager, label, text, writing};
use reference_citation::quarto;
use reference_domain::Reference;
use std::path::{Path, PathBuf};

use gpui::{ClipboardItem, Context, Entity, WeakEntity, Window, div, prelude::*, px, rgb};
use gpui_kit::component::{
    Disableable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputState},
    v_flex,
};
use std::{collections::HashMap, io, sync::Arc};

fn destination(path: &Path) -> Result<PathBuf, &'static str> {
    if !path.is_absolute()
        || !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
    {
        return Err("quarto-path");
    }
    match path.symlink_metadata() {
        Ok(_) => Err("quarto-exists"),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(path.to_owned()),
        Err(_) => Err("quarto-write"),
    }
}

fn report(works: &[Reference], export: &quarto::Export) -> String {
    let mut lines = Vec::new();
    let names = works
        .iter()
        .map(|work| (work.id, work.citation_key.as_str()))
        .collect::<HashMap<_, _>>();
    for (level, messages) in [
        ("quarto-error", export.errors()),
        ("quarto-warning", export.warnings()),
    ] {
        for message in messages {
            let key = names.get(&message.id).copied().unwrap_or("?");
            lines.push(format!(
                "{}  @{}   {}",
                label(level),
                key,
                text::warning(&message.message)
            ));
        }
    }
    if lines.is_empty() {
        lines.push(label("quarto-ready").to_owned());
    }
    lines.push(String::new());
    lines.extend(works.iter().map(|work| {
        format!(
            "@{}   {}",
            work.citation_key.as_str(),
            crate::form::single_line(&work.bibliography.title)
        )
    }));
    lines.join("\n")
}

struct Review {
    owner: WeakEntity<Manager>,
    generation: u64,
    db: PathBuf,
    path: Entity<InputState>,
    export: Arc<quarto::Export>,
    summary: gpui::SharedString,
    keys: String,
    count: usize,
    busy: bool,
    error: Option<&'static str>,
}

impl Manager {
    pub(super) fn bibliography(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sample
            || self.stale(cx)
            || self.works.is_empty()
            || self.plan.is_some()
            || self.editor.is_some()
            || window.has_active_dialog(cx)
        {
            self.status = label("styles-pick").into();
            return;
        }
        self.busy = true;
        self.status = label("quarto-checking").into();
        let generation = self.runtime.generation;
        let works = self.works.clone();
        let task = cx.background_spawn(async move {
            let export = quarto::prepare(&works)?;
            let summary = report(&works, &export);
            let keys = works
                .iter()
                .map(|work| format!("@{}", work.citation_key.as_str()))
                .collect::<Vec<_>>()
                .join("; ");
            reference_citation::Result::Ok((export, summary, format!("[{keys}]")))
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = task.await;
            // A closed window cannot present a new confirmation dialog.
            let _ = view.update_in(cx, |this, window, cx| {
                if this.runtime.generation != generation {
                    return;
                }
                this.busy = false;
                this.status.clear();
                cx.notify();
                if this.discard_stale(cx) {
                    return;
                }
                let Ok((export, summary, keys)) = result else {
                    this.status = label("quarto-read").into();
                    return;
                };
                let default = this.db.with_file_name("references.json");
                let path = cx.new(|cx| {
                    InputState::new(window, cx)
                        .default_value(default.to_str().unwrap_or("").to_owned())
                });
                let owner = cx.weak_entity();
                let review = cx.new(|_| Review {
                    owner,
                    generation,
                    db: this.db.clone(),
                    path,
                    export: Arc::new(export),
                    summary: summary.into(),
                    keys,
                    count: this.works.len(),
                    busy: false,
                    error: None,
                });
                window.open_dialog(cx, move |dialog, _, cx| {
                    let busy = review.read(cx).busy;
                    dialog
                        .title(label("quarto-heading"))
                        .centered()
                        .w(px(740.))
                        .overlay_closable(false)
                        .close_button(!busy)
                        .keyboard(!busy)
                        .child(review.clone())
                });
            });
        })
        .detach();
    }
}

impl Review {
    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let pick = cx.prompt_for_new_path(
            self.db.parent().unwrap_or(Path::new(".")),
            Some("references.json"),
        );
        self.busy = true;
        self.error = None;
        cx.notify();
        cx.spawn_in(window, async move |view, cx| {
            let result = pick.await;
            // Never modify the path in a different dialog.
            let _ = view.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(Ok(Some(path))) => {
                        if let Some(path) = path.to_str() {
                            this.path.update(cx, |input, cx| {
                                input.set_value(path.to_owned(), window, cx)
                            });
                        } else {
                            this.error = Some("quarto-path");
                        }
                    }
                    Ok(Ok(None)) => {}
                    _ => this.error = Some("quarto-manual"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || !self.export.errors().is_empty() || self.path.read(cx).is_composing() {
            return;
        }
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let manager = owner.read(cx);
        if manager.runtime.generation != self.generation || manager.stale(cx) {
            self.error = Some("paper-stale");
            cx.notify();
            return;
        }
        let works = manager.works.clone();
        let export = self.export.clone();
        let db = self.db.clone();
        let path = PathBuf::from(self.path.read(cx).value().as_str());
        self.busy = true;
        self.error = None;
        cx.notify();
        let task = cx.background_spawn(async move {
            let dest = destination(&path)?;
            if !writing::unchanged(&db, &works) {
                return Err("paper-stale");
            }
            export.save(&dest).map_err(|err| match err {
                reference_citation::Error::Io(ref error)
                    if error.kind() == io::ErrorKind::AlreadyExists =>
                {
                    "quarto-exists"
                }
                _ => "quarto-write",
            })?;
            Ok(dest)
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = task.await;
            // Only report completion to the originating window.
            let _ = view.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(path) => {
                        let _ = this.owner.update(cx, |manager, cx| {
                            manager.status =
                                format!("{}  {}", label("quarto-saved"), path.display());
                            cx.notify();
                        });
                        window.close_dialog(cx);
                    }
                    Err(key) => this.error = Some(key),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for Review {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let blocked = self.busy || !self.export.errors().is_empty();
        v_flex()
            .w_full()
            .text_size(px(14.))
            .gap_2()
            .child(format!(
                "{} {}     {} {}     {} {}",
                self.count,
                label("style-count"),
                label("quarto-error"),
                self.export.errors().len(),
                label("quarto-warning"),
                self.export.warnings().len()
            ))
            .child(label("quarto-help"))
            .child(
                div()
                    .h(px(165.))
                    .id("quarto-report")
                    .overflow_y_scroll()
                    .child(self.summary.clone()),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.path)
                                .small()
                                .aria_label(label("quarto-path"))
                                .disabled(self.busy),
                        ),
                    )
                    .child(
                        Button::new("quarto-browse")
                            .small()
                            .outline()
                            .label(label("quarto-browse"))
                            .disabled(self.busy)
                            .on_click(cx.listener(|this, _, window, cx| this.browse(window, cx))),
                    ),
            )
            .when_some(self.error, |panel, key| {
                panel.child(div().text_color(rgb(crate::view::ERROR)).child(label(key)))
            })
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("quarto-copy")
                            .small()
                            .outline()
                            .label(label("quarto-copy"))
                            .disabled(blocked)
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(this.keys.clone()))
                            })),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("quarto-cancel")
                            .small()
                            .ghost()
                            .label(label("style-cancel"))
                            .disabled(self.busy)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("quarto-save")
                            .small()
                            .primary()
                            .label(label("quarto-save"))
                            .disabled(blocked)
                            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                    ),
            )
    }
}
