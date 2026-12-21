//! Staged manager operations and file chooser callbacks.

mod picker;
#[cfg(test)]
mod tests;

use self::picker::Picker;

use std::{collections::BTreeSet, path::PathBuf};

use gpui::{Context, PromptButton, PromptLevel, Window, prelude::*, px};
use gpui_kit::component::{WindowExt as _, button::Button, v_flex};
use reference_citation::{
    Error, Rendered, Result,
    catalog::{Catalog, ImportPlan},
};

use super::{
    contract::{Action, Manager, Output},
    model::{document, format, samples},
};
use crate::{config, label};

fn invalid(key: &'static str) -> Error {
    Error::Invalid(label(key).to_owned())
}

fn output_path(mut path: PathBuf, html: bool) -> Result<PathBuf> {
    let ext = if html { "html" } else { "txt" };
    match path.extension() {
        None => {
            path.set_extension(ext);
        }
        Some(current) if current.eq_ignore_ascii_case(ext) => (),
        _ => return Err(invalid("csl-save-extension")),
    }
    Ok(path)
}

// A successful comparison of a single row must never authorize installation
// of an unrenderable sibling or a broken pre-existing dependent style.
fn trial(plan: &ImportPlan) -> Result<()> {
    let records = samples(None)?;
    let mut tested = BTreeSet::new();
    for change in &plan.changes {
        for id in std::iter::once(&change.next.id).chain(&change.children) {
            if !tested.insert(id) {
                continue;
            }
            let resolved = plan.resolve(id)?;
            let check = || -> Result<()> {
                let rendered = format(&resolved.xml, "", &records, &[])?;
                document(&rendered, Output::Citation)?;
                document(&rendered, Output::Bibliography)?;
                Ok(())
            };
            check().map_err(|err| {
                Error::Invalid(format!(
                    "{} {} ({err})",
                    label("csl-failed-trial"),
                    resolved.info.title
                ))
            })?;
        }
    }
    Ok(())
}

fn feedback(error: Error) -> String {
    let detail = error.to_string();
    if let Some((name, id)) = detail.rsplit_once(" requires independent parent ") {
        return format!("{name}{} {id}", label("csl-parent-needed"));
    }
    match detail.as_str() {
        "Provide a distinct CSL title" => label("csl-duplicate-prompt").into(),
        "Select a local .csl file" => label("csl-extension").into(),
        "Choose a new or empty export folder" => label("csl-path-export").into(),
        "Stale CSL import" | "CSL catalog changed. Reopen to review." => label("csl-stale").into(),
        text if text.starts_with("Protected bundled CSL:") => label("csl-protected").into(),
        _ => format!("{} {detail}", label("csl-failed")),
    }
}

fn can_delete(catalog: &Catalog, id: &str, default: &str) -> Result<()> {
    if catalog.get(id).is_none_or(|s| s.builtin) {
        return Err(invalid("csl-delete-builtin"));
    }
    if id == default {
        return Err(invalid("csl-delete-default"));
    }
    if let Some(child) = catalog
        .styles()
        .iter()
        .find(|s| s.parent.as_deref() == Some(id))
    {
        return Err(Error::Invalid(format!(
            "{} {}",
            label("csl-delete-parent"),
            child.title
        )));
    }
    Ok(())
}

enum Job {
    Stage(Vec<PathBuf>),
    Rollback(String),
    Confirm(Box<ImportPlan>, usize),
    Duplicate(String),
    Delete(PathBuf, String),
    Export(PathBuf),
    Save(PathBuf, Output, bool, Rendered, bool),
}

enum Done {
    Review(Box<ImportPlan>),
    Select(String, &'static str),
    Message(String),
    Saved(String, Vec<String>),
}

impl Job {
    fn run(self, catalog: &mut Catalog, id: &str) -> Result<Done> {
        let staged = match self {
            Self::Stage(files) => catalog.stage(&files)?,
            Self::Rollback(revision) => catalog.stage_rollback(id, &revision)?,
            Self::Confirm(plan, index) => {
                let selected = plan
                    .changes
                    .get(index)
                    .ok_or_else(|| invalid("csl-no-result"))?
                    .next
                    .id
                    .clone();
                catalog.apply(*plan, true)?;
                return Ok(Done::Select(selected, "csl-applied"));
            }
            Self::Duplicate(title) => {
                let copy = catalog.duplicate(id, &title)?;
                return Ok(Done::Select(copy.id, "csl-duplicate-ok"));
            }
            Self::Delete(db, default) => {
                let latest = config::library(&db)?.style_id;
                can_delete(catalog, id, &latest)?;
                catalog.delete(id, &[default, latest.clone()])?;
                return Ok(Done::Select(latest, "csl-delete-ok"));
            }
            Self::Export(folder) => {
                let file = catalog.export(id, &folder)?;
                return Ok(Done::Message(format!(
                    "{} {}",
                    label("csl-export-ok"),
                    file.display()
                )));
            }
            Self::Save(path, output, html, result, remember) => {
                let path = output_path(path, html)?;
                let doc = document(&result, output)?;
                doc.save(&path, html).map_err(|err| match err {
                    Error::Io(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                        invalid("csl-save-existing")
                    }
                    err => err,
                })?;
                let key = if remember && config::remember_style(id).is_err() {
                    "csl-recent-failed"
                } else if !html && doc.lossy {
                    "csl-save-lossy"
                } else {
                    "csl-save-ok"
                };
                return Ok(Done::Saved(
                    format!("{} {}", label(key), path.display()),
                    config::recent_styles(),
                ));
            }
        };
        if staged.changes.is_empty() {
            return Ok(Done::Message(label("csl-import-none").to_owned()));
        }
        trial(&staged)?;
        Ok(Done::Review(Box::new(staged)))
    }
}

impl Manager {
    /// Handle a file action only when it belongs to the current review phase.
    pub(super) fn files(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.plan.is_some() != matches!(action, Action::Confirm | Action::Cancel) {
            return;
        }
        if matches!(action, Action::Cancel) {
            self.plan = None;
            self.review = 0;
            self.status = label("csl-cancelled").into();
            self.refresh(cx);
            return;
        }
        if self.catalog.is_none() {
            return;
        }
        self.runtime.generation = self.runtime.generation.wrapping_add(1);
        match action {
            Action::Import => self.pick(Picker::Import, window, cx),
            Action::Export => self.pick(Picker::Export, window, cx),
            Action::Save(output, html) if self.preview.is_some() => {
                self.pick(Picker::Save(output, html), window, cx)
            }
            Action::Rollback => self.revisions(window, cx),
            Action::Duplicate => {
                let input = self.title.read(cx);
                if input.is_composing() {
                    return;
                }
                let title = input.value().trim().to_owned();
                if title.is_empty() {
                    self.status = label("csl-duplicate-prompt").into();
                } else {
                    self.execute(Job::Duplicate(title), window, cx);
                }
            }
            Action::Confirm if self.preview.is_some() => {
                if let Some(plan) = &self.plan {
                    self.execute(
                        Job::Confirm(Box::new(plan.clone()), self.review),
                        window,
                        cx,
                    );
                }
            }
            Action::Delete => self.delete_prompt(window, cx),
            _ => self.status = label("csl-no-result").into(),
        }
        cx.notify();
    }

    fn revisions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(catalog) = &self.catalog else {
            return;
        };
        let versions = match catalog.history(&self.selected) {
            Ok(items) if !items.is_empty() => items,
            Ok(_) => {
                self.status = label("csl-no-history").into();
                return;
            }
            Err(err) => {
                self.status = feedback(err);
                return;
            }
        };
        if let [only] = versions.as_slice() {
            return self.execute(Job::Rollback(only.revision.clone()), window, cx);
        }
        let owner = cx.entity();
        let generation = self.runtime.generation;
        window.open_dialog(cx, move |dialog, _, _| {
            dialog
                .title(label("csl-history"))
                .centered()
                .w(px(620.))
                .child(label("csl-history-hint"))
                .child(
                    v_flex()
                        .id("csl-versions")
                        .max_h(px(320.))
                        .overflow_y_scroll()
                        .gap_1()
                        .children(versions.iter().enumerate().map(|(n, version)| {
                            let owner = owner.clone();
                            let revision = version.revision.clone();
                            let short = revision.get(..12).unwrap_or(&revision);
                            let date = version.updated.as_deref().unwrap_or_default();
                            Button::new(("csl-version", n))
                                .w_full()
                                .flex_none()
                                .justify_start()
                                .outline()
                                .label(format!("{short}   {date}   {}", version.title))
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    owner.update(cx, |this, cx| {
                                        if generation == this.runtime.generation && !this.busy {
                                            this.execute(
                                                Job::Rollback(revision.clone()),
                                                window,
                                                cx,
                                            );
                                        }
                                    });
                                })
                        })),
                )
        });
    }

    fn delete_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(catalog) = &self.catalog else {
            return;
        };
        if let Err(err) = can_delete(catalog, &self.selected, &self.default_id) {
            self.status = err.to_string();
            return;
        }
        let Some(info) = catalog.get(&self.selected) else {
            return;
        };
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!("{} {}", label("csl-delete-title"), info.title),
            Some(label("csl-delete-info")),
            &[
                PromptButton::cancel(label("cancel")),
                PromptButton::new(label("csl-delete-confirm")),
            ],
            cx,
        );
        self.busy = true;
        let generation = self.runtime.generation;
        cx.spawn_in(window, async move |view, cx| {
            let confirmed = matches!(answer.await, Ok(1));
            // A closed manager cancels an outstanding confirmation.
            let _ = view.update_in(cx, |this, window, cx| {
                if generation != this.runtime.generation {
                    return;
                }
                this.busy = false;
                if confirmed {
                    this.execute(
                        Job::Delete(this.db.clone(), this.default_id.clone()),
                        window,
                        cx,
                    );
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn execute(&mut self, job: Job, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut catalog) = self.catalog.clone() else {
            return;
        };
        self.busy = true;
        self.status = label("csl-processing").into();
        let generation = self.runtime.generation;
        let selected = self.selected.clone();
        let task = cx.background_executor().spawn(async move {
            let result = job.run(&mut catalog, &selected)?;
            Ok::<_, Error>((catalog, result))
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = task.await;
            // Drop stale results when the view has closed or moved to another request.
            let _ = view.update_in(cx, |this, window, cx| {
                if generation != this.runtime.generation {
                    return;
                }
                this.busy = false;
                match result {
                    Ok((_, Done::Review(plan))) => {
                        this.status = format!("{} {}", plan.changes.len(), label("csl-review"));
                        this.plan = Some(*plan);
                        this.review = 0;
                        this.refresh(cx);
                    }
                    Ok((catalog, Done::Select(id, key))) => {
                        this.catalog = Some(catalog);
                        this.selected = id;
                        this.plan = None;
                        this.review = 0;
                        if this.pinned.as_ref().is_some_and(|id| {
                            this.catalog.as_ref().and_then(|c| c.get(id)).is_none()
                        }) {
                            this.pinned = None;
                        }
                        if key == "csl-duplicate-ok" {
                            this.title
                                .update(cx, |state, cx| state.set_value("", window, cx));
                        }
                        this.status = label(key).into();
                        this.refresh(cx);
                    }
                    Ok((_, Done::Message(message))) => this.status = message,
                    Ok((_, Done::Saved(message, recent))) => {
                        this.status = message;
                        this.recent = recent;
                    }
                    Err(err) => this.status = feedback(err),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
