//! Local comparison of a guideline example and installed styles.
mod panel;
#[cfg(test)]
mod tests;

use gpui::{Context, Entity, WeakEntity, Window, prelude::*, px};
use gpui_kit::component::{
    WindowExt as _,
    input::{InputEvent, TextareaState},
};
use reference_citation::{RichText, catalog::Catalog, similarity};
use reference_domain::Reference;
use std::{
    cell::Cell,
    collections::HashMap,
    sync::{Arc, LazyLock},
};

use super::{contract::Manager, journals, model};

const BATCH: usize = 64;

fn label(key: &'static str) -> &'static str {
    static TEXT: LazyLock<HashMap<&str, &str>> = LazyLock::new(|| {
        include_str!("recommend/ja.tsv")
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .collect()
    });
    TEXT.get(key).copied().unwrap_or(key)
}

struct Row {
    id: String,
    title: String,
    percent: u8,
    preview: String,
}

// Mark contiguous raised runs for scoring even when CSL splits their formatting.
fn text(line: Option<&RichText>) -> String {
    let mut out = String::new();
    let mut raised = false;
    for run in line.into_iter().flatten() {
        if run.superscript && !raised {
            out.push('^');
        }
        out.push_str(&run.text);
        raised = run.superscript;
    }
    out
}

fn rank(
    catalog: &Catalog,
    locale: &str,
    work: &Reference,
    example: &str,
    start: usize,
    count: usize,
) -> Vec<Row> {
    let mut rows = Vec::new();
    for style in catalog.styles().iter().skip(start).take(count.min(BATCH)) {
        let output = catalog.resolve(&style.id).and_then(|resolved| {
            model::format(&resolved.xml, locale, std::slice::from_ref(work), &[])
        });
        // One unsupported or unreadable style only increases the skipped count.
        let Ok(output) = output else { continue };
        let citation = text(output.citations.first());
        let entry = text(output.bibliography.first());
        rows.push(Row {
            id: style.id.clone(),
            title: style.title.clone(),
            percent: similarity::score(example, &citation, &entry),
            preview: format!("{citation}   {entry}").chars().take(180).collect(),
        });
    }
    rows.sort_by_key(|row| std::cmp::Reverse(row.percent));
    rows
}

struct Panel {
    owner: WeakEntity<Manager>,
    generation: u64,
    catalog: Arc<Catalog>,
    locale: String,
    work: Reference,
    sample: bool,
    input: Entity<TextareaState>,
    rows: Vec<Row>,
    checked: usize,
    busy: bool,
    error: Option<&'static str>,
}

impl Manager {
    /// Open an offline comparison using the current work or one built-in example.
    pub(super) fn open_example(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.plan.is_some() || self.editor.is_some() || window.has_active_dialog(cx)
        {
            return;
        }
        let Some(catalog) = self.catalog.clone() else {
            return;
        };
        let selected = self.works.get(self.item);
        let Some(work) = selected
            .cloned()
            .or_else(|| model::samples(Some(0)).ok()?.pop())
        else {
            self.status = label("failed").into();
            cx.notify();
            return;
        };
        let owner = cx.weak_entity();
        let input = cx.new(|cx| TextareaState::new(window, cx).placeholder(label("hint")));
        let panel = cx.new(|cx: &mut Context<Panel>| {
            cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.rows.clear();
                    this.checked = 0;
                    this.error = None;
                    cx.notify();
                }
            })
            .detach();
            Panel {
                owner,
                generation: self.runtime.generation,
                catalog: Arc::new(catalog),
                locale: self.locale.clone(),
                work,
                sample: self.sample || selected.is_none(),
                input: input.clone(),
                rows: vec![],
                checked: 0,
                busy: false,
                error: None,
            }
        });
        let first = Cell::new(true);
        window.open_dialog(cx, move |dialog, window, cx| {
            if first.replace(false) {
                input.update(cx, |input, cx| input.focus(window, cx));
            }
            dialog
                .title(label("title"))
                .centered()
                .w((window.viewport_size().width - px(48.)).min(px(736.)))
                .overlay_closable(false)
                .on_ok(|_, _, _| false)
                .child(panel.clone())
        });
    }
}

impl Panel {
    fn compare(&mut self, cx: &mut Context<Self>) {
        let input = self.input.read(cx);
        let example = input.value();
        if self.busy
            || input.is_composing()
            || example.trim().is_empty()
            || example.chars().count() > 4096
        {
            return;
        }
        let start = self.checked;
        let count = BATCH.min(self.catalog.styles().len().saturating_sub(start));
        if count == 0 {
            return;
        }
        self.busy = true;
        self.error = None;
        cx.notify();

        let catalog = self.catalog.clone();
        let locale = self.locale.clone();
        let mut work = self.work.clone();
        let task = cx.background_spawn(async move {
            journals::apply(std::slice::from_mut(&mut work))?;
            let rows = rank(&catalog, &locale, &work, &example, start, count);
            reference_citation::Result::Ok((example, rows))
        });
        cx.spawn(async move |panel, cx| {
            let result = task.await;
            // Closing the dialog discards the comparison and its source text.
            let _ = panel.update(cx, |this, cx| {
                this.busy = false;
                cx.notify();
                let Ok((example, rows)) = result else {
                    this.error = Some("failed");
                    return;
                };
                if this.checked != start || this.input.read(cx).value() != example {
                    return;
                }
                this.checked += count;
                this.rows.extend(rows);
                if start > 0 {
                    this.rows.sort_by_key(|row| std::cmp::Reverse(row.percent));
                }
            });
        })
        .detach();
    }

    fn select(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy
            || self.input.read(cx).is_composing()
            || !self.rows.iter().any(|row| row.id == id)
        {
            return;
        }
        let accepted = self.owner.update(cx, |manager, cx| {
            if manager.busy || manager.runtime.generation != self.generation {
                return false;
            }
            manager.selected = id.into();
            manager.refresh(cx);
            true
        });
        if matches!(accepted, Ok(true)) {
            window.close_dialog(cx);
        } else {
            self.error = Some("stale");
            cx.notify();
        }
    }
}
