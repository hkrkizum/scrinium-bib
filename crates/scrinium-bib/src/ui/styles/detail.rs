//! The output tab follows one saved reference independently of the manuscript.
use super::{
    Catalog, Choice, LibraryView, Output, ReferenceId, SqliteStore, catalog_dir, copy, document,
    format, journals, model::pinned,
};
use crate::ui::inspector::Panel;
use gpui::Context;
use reference_citation::Rendered;
use std::path::Path;

#[cfg(test)]
mod tests;
mod view;

type Outcome<T> = Result<T, &'static str>;

/// Use the same style pin and dictionary for single-work previews and quick copies.
pub(super) fn render_selection(
    catalog: &Catalog,
    db: &Path,
    ids: &[ReferenceId],
    choice: &Choice,
) -> Outcome<Rendered> {
    let style = pinned(catalog, &choice.id, &choice.revision).map_err(|_| "styles-missing")?;
    let mut works = SqliteStore::read_selection(db, ids).map_err(|_| "styles-pick")?;
    let notes = journals::apply(&mut works).map_err(|_| "styles-failed")?;
    let mut rendered =
        format(&style.xml, &choice.locale, &works, &[]).map_err(|_| "styles-failed")?;
    rendered.warnings.extend(notes);
    Ok(rendered)
}

fn trial(base: &Choice, id: &str, title: &str) -> Choice {
    Choice {
        title: title.into(),
        id: id.into(),
        revision: String::new(),
        locale: base.locale.clone(),
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Request {
    id: ReferenceId,
    source: u64,
    choice: Choice,
}

struct Answer {
    styles: Vec<(String, String)>,
    rendered: Outcome<Rendered>,
}

#[derive(Default)]
pub(super) struct Detail {
    active: bool,
    trial: Option<Choice>,
    request: Option<Request>,
    answer: Option<Outcome<Answer>>,
    serial: u64,
    task: Option<gpui::Task<()>>,
    notice: Option<&'static str>,
}

impl Detail {
    fn start(&mut self, key: Option<Request>) -> Option<u64> {
        if self.request == key {
            return None;
        }
        self.request = key;
        self.serial = self.serial.wrapping_add(1);
        self.task = None;
        self.notice = None;
        self.answer = None;
        self.request.as_ref().map(|_| self.serial)
    }

    fn accept(&mut self, serial: u64, answer: Outcome<Answer>) -> bool {
        if self.serial != serial || self.request.is_none() {
            return false;
        }
        self.answer = Some(answer);
        true
    }

    pub(super) fn invalidate(&mut self) {
        self.start(None);
    }

    pub(super) fn follow_manager(&mut self) {
        self.trial = None;
        self.invalidate();
    }
}

fn render_one(db: &Path, request: &Request) -> Outcome<Answer> {
    let catalog = Catalog::open(catalog_dir()).map_err(|_| "styles-catalog")?;
    let rendered = render_selection(&catalog, db, &[request.id], &request.choice);
    let styles = catalog
        .styles()
        .iter()
        .map(|s| (s.id.clone(), s.title.clone()))
        .collect();
    Ok(Answer { styles, rendered })
}

// A search can remove the edited item from the grid without dismissing its
// draft. Mirror the inspector's rule for accepting the saved detail reply.
fn displayed(
    panel: &Panel,
    selected: Option<ReferenceId>,
    editing: Option<ReferenceId>,
) -> Option<ReferenceId> {
    let Panel::Preview(saved) = panel else {
        return None;
    };
    selected.or(editing).filter(|id| *id == saved.id)
}

impl LibraryView {
    pub(crate) fn detail_output_active(&self) -> bool {
        self.style_session.detail.active && !self.inspector.editing()
    }

    pub(crate) fn set_detail_output(&mut self, active: bool) {
        self.style_session.detail.active = active;
        self.style_session.detail.invalidate();
    }

    fn detail_request(&self) -> Option<Request> {
        let detail = &self.style_session.detail;
        if !detail.active
            || self.unavailable
            || self.query.in_trash()
            || !self.results.scope_ready()
        {
            return None;
        }
        Some(Request {
            id: displayed(&self.inspector.panel, self.selected, self.edit_id())?,
            source: self.results.source_revision,
            choice: detail.trial.clone().unwrap_or_else(|| self.style_choice()),
        })
    }

    // Rendering is demand driven. Only a changed key starts a task, and
    // navigation during the delay cancels it before opening the catalog.
    pub(crate) fn sync_detail_output(&mut self, visible: bool, cx: &mut Context<Self>) {
        let request = if visible { self.detail_request() } else { None };
        let detail = &mut self.style_session.detail;
        let Some(serial) = detail.start(request.clone()) else {
            return;
        };
        let Some(request) = request else { return };
        let db = self.database.clone();
        detail.task = Some(cx.spawn(async move |owner, cx| {
            let executor = cx.background_executor().clone();
            executor.timer(std::time::Duration::from_millis(110)).await;
            let answer = executor
                .spawn(async move { render_one(&db, &request) })
                .await;
            // A superseded request or a closed library has no destination.
            let _ = owner.update(cx, |this, cx| {
                if this.style_session.detail.accept(serial, answer) {
                    cx.notify();
                }
            });
        }));
    }

    fn copy_displayed(&mut self, serial: u64, which: Output, cx: &mut Context<Self>) {
        let Some(request) = self.detail_request() else {
            return;
        };
        let detail = &mut self.style_session.detail;
        if serial != detail.serial || detail.request.as_ref() != Some(&request) {
            return;
        }
        let Some(Ok(answer)) = detail.answer.as_ref() else {
            return;
        };
        let Ok(rendered) = &answer.rendered else {
            return;
        };
        let message = match document(rendered, which) {
            Ok(doc) => {
                if detail.trial.is_none() {
                    self.style_session.once = None;
                }
                copy(
                    doc,
                    &request.choice.id,
                    false,
                    !rendered.warnings.is_empty(),
                    cx,
                )
            }
            Err(_) => "styles-failed",
        };
        detail.notice = Some(message);
        self.results.notice = Some(message);
        cx.notify();
    }
}
