//! A research window is pinned to one library. It never publishes citations.
mod appraisal;
mod batches;
mod browse;
mod dashboard;
mod data;
mod editor;
mod explore;
mod extraction;
mod finding;
mod gallery;
mod gallery_state;
mod grid;
mod indexing;
mod layout_editor;
mod models;
mod projection;
use crate::services::research::pages;
mod screening;
use self::editor::{Definition, Edit};
use self::layout_editor::Layout;
use self::pages::Place;
#[cfg(test)]
use self::{
    editor::toggle,
    layout_editor::{Change, change},
};
use reference_domain::worksheet::{Cell, ViewId};
mod starters;
#[cfg(test)]
mod tests;
mod workspace;

use self::data::{Book, Catalog, Operation, execute, selection};
use self::starters::STARTERS;
use crate::ui::{
    LibraryView,
    theme::{ACCENT, ERROR, HOVER, INK, LINE, MUTED, TINT, rgb},
};
use crate::widgets::disclosure::Disclosure;
use gpui::{
    App, Bounds, Context, Div, ElementId, Entity, FontWeight, SharedString, WeakEntity, Window,
    WindowBounds, WindowOptions, div, prelude::*, px, size,
};
use gpui_kit::component::{
    Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputState},
    v_flex,
};
use reference_domain::{
    ReferenceId,
    research::{
        Assessment, Decision, ProjectId, ProjectSpec, ReportId, ResearchAction, ResearchEvent,
        ResearchProject, ResearchRow,
    },
    worksheet::{Column, Field, FieldId, FieldKind, FieldSpec, View, ViewKind, ViewSpec},
};
use scrinium_model::{candidate, review_list};
use std::{collections::BTreeSet, path::PathBuf};

fn t(key: &'static str) -> &'static str {
    crate::i18n::research(key).unwrap_or(key)
}

enum Mode {
    Browse,
    Assign(Box<explore::Assignment>),
    Find,
    Models(Box<models::Panel>),
    Fields,
    Definition(Box<Definition>),
    Value(Box<Edit>),
    Layout(Box<Layout>),
    DeleteView(Box<View>),
    Create,
    Add,
    Review(Box<screening::Panel>),
    Batches(Option<usize>, usize),
    Batch(Box<batches::Draft>),
    Dashboard(Box<dashboard::Dashboard>),
    Appraisal(Box<appraisal::Panel>),
    Remove(ResearchRow),
    History(data::Trail),
    Past(Vec<ReportId>),
}

struct Desk {
    path: PathBuf,
    owner: WeakEntity<LibraryView>,
    data: Catalog,
    mode: Mode,
    sidebar: ResearchSidebar,
    gallery: gallery_state::Gallery,
    atlas: explore::Panel,
    dash_summary: Option<dashboard::Dashboard>,
    search: finding::Search,
    reading: Option<extraction::Reading>,
    panel_width: f32,
    resizing: bool,
    form_scroll: gpui::ScrollHandle,
    starter: usize,
    selected: BTreeSet<ReportId>,
    choices: Vec<(ReportId, String)>,
    inputs: Vec<Entity<InputState>>,
    busy: bool,
    error: String,
    page: usize,
    active: Option<ViewId>,
    rows: Vec<ResearchRow>,
    scroll: gpui::ScrollHandle,
}

#[derive(Clone, Copy)]
struct ResearchPane {
    origin: f32,
    width: f32,
}

impl ResearchPane {
    const MIN_WIDTH: f32 = 760.;
    const DIVIDER: f32 = 7.;

    fn compact(self) -> bool {
        self.width < Self::MIN_WIDTH
    }

    fn fields(self, requested: f32) -> Option<f32> {
        // Keep 485 pixels for the embedded PDF reader and its toolbar.
        (!self.compact()).then(|| requested.clamp(245., self.width - 485. - Self::DIVIDER))
    }

    fn drag(self, x: f32) -> Option<f32> {
        self.fields(self.origin + self.width - x)
    }
}

#[derive(Default)]
struct ResearchSidebar {
    panel: Disclosure,
    projects: Disclosure,
    tools: Disclosure,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Navigation {
    Sidebar,
    Rail,
    Toolbar,
    IconBar,
}

impl ResearchSidebar {
    // Narrow forms already have their own back button. Temporarily hiding
    // navigation must not change the user's full-width or section preferences.
    fn layout(&self, pane: ResearchPane, browsing: bool) -> Option<Navigation> {
        match (pane.compact(), self.panel.is_open()) {
            (true, _) if !browsing => None,
            (true, true) => Some(Navigation::Toolbar),
            (true, false) => Some(Navigation::IconBar),
            (false, true) => Some(Navigation::Sidebar),
            (false, false) => Some(Navigation::Rail),
        }
    }
}

enum Entry {
    Projects,
    Settings,
    Similar(ReferenceId),
}
impl LibraryView {
    pub(super) fn open_research(&self, cx: &mut Context<Self>) {
        self.research_window(Entry::Projects, cx)
    }

    pub(crate) fn open_models(&self, cx: &mut Context<Self>) {
        self.research_window(Entry::Settings, cx)
    }

    pub(crate) fn open_similar(&self, cx: &mut Context<Self>) {
        if let Some(id) = self.selected {
            self.research_window(Entry::Similar(id), cx);
        }
    }

    fn research_window(&self, entry: Entry, cx: &mut Context<Self>) {
        let owner = cx.weak_entity();
        let path = self.database.clone();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1150.), px(750.)),
                cx,
            ))),
            window_min_size: Some(size(px(ResearchPane::MIN_WIDTH), px(510.))),
            ..crate::ui::window_options()
        };
        let task = crate::ui::dock::open(options, t("title"), cx, move |window, cx| {
            cx.new(|cx: &mut Context<Desk>| {
                let close = cx.entity();
                crate::ui::dock::guard(cx, move |_, cx| {
                    close.update(cx, |desk, cx| {
                        if desk.busy {
                            return false;
                        }
                        if desk.reading.as_ref().is_some_and(|r| r.changed(desk, cx)) {
                            desk.fail(t("finish"), cx);
                            return false;
                        }
                        desk.search.stop();
                        true
                    })
                });
                crate::ui::dismiss::on_escape(window, cx, |desk, window, cx| {
                    if desk.busy
                        || desk
                            .inputs
                            .iter()
                            .any(|input| input.read(cx).is_composing())
                    {
                        return;
                    }
                    if desk.reading.is_some() {
                        desk.leave_page(cx);
                    } else if !desk.appraisal_back(cx) {
                        if matches!(desk.mode, Mode::Browse) && desk.atlas.quick.is_some() {
                            desk.switch_analysis(None, cx);
                        } else if matches!(desk.mode, Mode::Browse) {
                            crate::ui::dock::close(window, cx)
                        } else {
                            desk.cancel(cx)
                        }
                    }
                });
                let mut desk = Desk {
                    path,
                    owner,
                    data: Catalog::default(),
                    mode: Mode::Browse,
                    sidebar: ResearchSidebar::default(),
                    gallery: Default::default(),
                    atlas: Default::default(),
                    dash_summary: None,
                    search: finding::Search::default(),
                    reading: None,
                    panel_width: 365.,
                    resizing: false,
                    form_scroll: gpui::ScrollHandle::new(),
                    starter: 0,
                    selected: BTreeSet::new(),
                    choices: Vec::new(),
                    inputs: Vec::new(),
                    busy: false,
                    error: String::new(),
                    page: 0,
                    active: None,
                    rows: Vec::new(),
                    scroll: gpui::ScrollHandle::new(),
                };
                match entry {
                    Entry::Projects => desk.refresh(cx),
                    Entry::Settings => desk.model_settings(window, cx),
                    Entry::Similar(id) => desk.similar_search(id, window, cx),
                }
                desk
            })
        });
        cx.spawn(async move |owner, cx| {
            if task.await.is_err() {
                let _ = owner.update(cx, |view, cx| {
                    view.results.notice = Some("research-error");
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

impl Desk {
    fn chosen_ids(&self, cx: &App) -> Option<Vec<ReferenceId>> {
        let library = self.owner.upgrade()?;
        let view = library.read(cx);
        if view.database != self.path || view.unavailable {
            return None;
        }
        let checked: Vec<_> = view
            .classification
            .selection
            .checked
            .iter()
            .copied()
            .collect();
        Some(selection(view.query.in_trash(), &checked, view.selected))
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        if let Some(ids) = self.chosen_ids(cx) {
            self.run(Operation::Open(ids), cx);
        } else {
            self.fail(t("library-changed"), cx)
        }
    }

    fn project(&self) -> Option<ProjectId> {
        self.data.book.as_ref().map(|book| book.project.id)
    }

    fn run(&mut self, op: Operation, cx: &mut Context<Self>) {
        self.request(self.project(), op, cx);
    }

    fn request(&mut self, id: Option<ProjectId>, op: Operation, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if !self
            .owner
            .upgrade()
            .is_some_and(|view| view.read(cx).database == self.path && !view.read(cx).unavailable)
        {
            self.fail(t("library-changed"), cx);
            return;
        }
        self.busy = true;
        self.error.clear();
        self.data.message.clear();
        let path = self.path.clone();
        let writer = self.data.writer.take();
        let task =
            cx.background_spawn(async move { data::execute_with_writer(&path, id, op, writer) });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |desk, cx| {
                desk.busy = false;
                match result {
                    Err(reason) => desk.error = reason,
                    Ok(mut data) => {
                        if data.reload_failed {
                            desk.cancel(cx);
                            desk.fail(t("refresh-error"), cx);
                        } else if let Some(history) = data.history.take() {
                            desk.mode = Mode::History(history);
                        } else if let Some(reports) = data.past.take() {
                            desk.mode = Mode::Past(reports);
                        } else {
                            if let Some(choices) = data.chosen.take() {
                                desk.choices = choices;
                            }
                            if id != desk.project() || matches!(desk.mode, Mode::Create) {
                                desk.page = 0;
                                desk.active = None;
                                desk.atlas = Default::default();
                            }
                            desk.mode = Mode::Browse;
                            desk.inputs.clear();
                            if let Some(selected) = data.saved_view {
                                desk.active = Some(selected);
                                desk.atlas.quick = None;
                                desk.page = 0;
                            }
                            desk.data = data;
                            desk.rebuild(cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn fail(&mut self, reason: &str, cx: &mut Context<Self>) {
        self.error = reason.into();
        cx.notify();
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        if self.search.stop() {
            return;
        }
        if matches!(self.mode, Mode::Models(_) | Mode::Find) && self.data.projects.is_empty() {
            self.refresh(cx);
        }
        self.search = finding::Search::default();
        self.mode = Mode::Browse;
        self.inputs.clear();
        self.error.clear();
        self.data.message.clear();
        cx.notify();
    }

    fn form(&mut self, mode: Mode, initial: &[&str], window: &mut Window, cx: &mut Context<Self>) {
        self.mode = mode;
        self.error.clear();
        self.data.message.clear();
        self.inputs = initial
            .iter()
            .map(|s| cx.new(|cx| InputState::new(window, cx).default_value((*s).to_owned())))
            .collect();
        if let Some(first) = self.inputs.first() {
            first.update(cx, |input, cx| input.focus(window, cx));
        }
        cx.notify();
    }

    fn value(&self, index: usize, cx: &App) -> String {
        self.inputs[index].read(cx).value().trim().to_owned()
    }

    fn input(&self, index: usize, key: &'static str) -> Div {
        v_flex()
            .w_full()
            .flex_shrink_0()
            .gap_1()
            .child(muted(t(key)))
            .child(Input::new(&self.inputs[index]).aria_label(t(key)))
    }
}

fn button(
    id: impl Into<ElementId>,
    name: impl Into<SharedString>,
    cx: &Context<Desk>,
    f: impl Fn(&mut Desk, &mut Window, &mut Context<Desk>) + 'static,
) -> Button {
    Button::new(id)
        .label(name)
        .small()
        .outline()
        .on_click(cx.listener(move |this, _, window, cx| {
            if !this.busy {
                f(this, window, cx)
            }
        }))
}
fn muted(text: impl Into<SharedString>) -> Div {
    div().text_sm().text_color(rgb(MUTED)).child(text.into())
}
fn heading(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(18.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text.into())
}
fn back(cx: &Context<Desk>) -> Button {
    button("cancel", t("cancel"), cx, |d, _, cx| d.cancel(cx)).ghost()
}

#[cfg(test)]
mod worksheet_tests;
