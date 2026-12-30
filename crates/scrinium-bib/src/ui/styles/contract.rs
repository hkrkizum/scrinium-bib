//! Shared state read by the manager view and commands handled by its controller.

use std::path::PathBuf;

use gpui::{Entity, WeakEntity};
use gpui_kit::component::input::InputState;
use reference_citation::{
    Rendered,
    catalog::{Catalog, ImportPlan},
};
use reference_domain::Reference;

use crate::ui::LibraryView;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum Source {
    #[default]
    All,
    Favorites,
    Recent,
    Builtin,
    Personal,
}

// None selects everything. An empty string matches missing metadata.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct Filters {
    pub(super) source: Source,
    pub(super) format: Option<String>,
    pub(super) subject: Option<String>,
    pub(super) language: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Output {
    Citation,
    Bibliography,
}

#[derive(Clone, Debug)]
pub(super) enum Action {
    Filter(Filters),
    Reset,
    Reload,
    UseSelection,
    AppendSelection,
    Preflight(bool),
    Papers,
    Quarto,
    Select(String),
    Favorite(String),
    Pin,
    Locale(String),
    Sample(Option<usize>),
    Item(usize),
    Move(usize, usize),
    Site(super::manuscript::SiteEdit),
    Open(usize),
    UseOnce,
    Default,
    Copy(Output),
    Save(Output, bool),
    Rtf(Output),
    Print(Output),
    Import,
    Review(usize),
    Confirm,
    Cancel,
    Duplicate,
    Export,
    Rollback,
    Delete,
    EditStyle,
    Compare,
    CommitEdit,
    CancelEdit,
    Browse,
    FindExample,
    Journals,
    Repository,
}

pub(super) struct Manager {
    pub(super) owner: WeakEntity<LibraryView>,
    pub(super) db: PathBuf,
    pub(super) search: Entity<InputState>,
    pub(super) locator: Entity<InputState>,
    pub(super) title: Entity<InputState>,
    pub(super) item: usize,
    pub(super) works: Vec<Reference>,
    pub(super) pages: Vec<String>,
    pub(super) sites: crate::ui::papers::Sites,
    pub(super) list_mode: bool,
    pub(super) sample: bool,
    pub(super) sample_kind: Option<usize>,
    pub(super) catalog: Option<Catalog>,
    pub(super) selected: String,
    pub(super) pinned: Option<String>,
    pub(super) default_id: String,
    pub(super) locale: String,
    pub(super) favorites: Vec<String>,
    pub(super) recent: Vec<String>,
    pub(super) preview: Option<Rendered>,
    pub(super) comparison: Option<Rendered>,
    pub(super) busy: bool,
    pub(super) status: String,
    pub(super) editor: Option<super::editor::Draft>,
    pub(super) edit: Option<super::editing::Session>,
    pub(super) plan: Option<ImportPlan>,
    pub(super) review: usize,
    pub(super) filters: Filters,
    pub(super) runtime: super::Runtime,
}
