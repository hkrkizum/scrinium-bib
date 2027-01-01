//! Interactive reference registration, editing, classification and search.

use crate::widgets::{dismiss, fonts, prompt, theme};
use crate::{
    config, contracts, i18n,
    services::{word_documents, word_pages, worker},
};

mod backups;
mod classification;
mod commands;
#[cfg(any(debug_assertions, test))]
use crate::services::research::samples as document_samples;
use scrinium_model::{form, pagination, selection};
mod dock;
mod duplicates;
mod editor_settings;
mod feedback;
mod files;
mod imports;
mod inspector;
mod layout;
mod libraries;
mod licenses;
mod localization;
mod metadata_editor;
mod naming;
use crate::services::papers;
mod preferences;
#[path = "imports/presets.rs"]
mod presets;
mod projects;
mod research;
mod saved_views;
mod settings;
mod sort;
mod style_clipboard;
mod style_smoke;
mod styles;
mod table;
mod unsaved;
mod view;
mod viewer;
mod word_panel;

use std::path::PathBuf;

use gpui::{
    App, Bounds, Context, Entity, KeyDownEvent, ScrollStrategy, UniformListScrollHandle, Window,
    WindowBounds, WindowOptions, prelude::*, px, size,
};
use gpui_kit::component::{
    WindowExt as _,
    input::{InputEvent, InputState, TextareaState},
};

use reference_domain::{Author, Reference, ReferenceId, ReferenceKind};

use crate::services::worker::{Command, Failure, Query, Scope, Worker};
use crate::ui::classification::Classification;
use crate::ui::editor_settings::EditorSettings;
use crate::ui::inspector::{Inspector, Intent, Panel, Preview, Reply};
use scrinium_model::form::{Draft, FormError};
type Event = worker::Event<crate::services::publishing::projects::Published>;

use crate::i18n::label;

struct TextField {
    input: Entity<InputState>,
    original: String,
    _key_preview: gpui::Subscription,
}

impl TextField {
    fn new(
        hint: &'static str,
        original: String,
        window: &mut Window,
        cx: &mut Context<LibraryView>,
    ) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(label(hint))
                .default_value(form::single_line(&original))
        });
        let preview = cx.subscribe_in(&input, window, |_, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        Self {
            input,
            original,
            _key_preview: preview,
        }
    }

    fn value(&self, cx: &App) -> String {
        form::field_value(&self.original, &self.input.read(cx).value())
    }
}

struct AuthorFields {
    saved: bool,
    organization: bool,
    family: TextField,
    given: TextField,
    group: TextField,
}

impl AuthorFields {
    fn new(author: Option<Author>, window: &mut Window, cx: &mut Context<LibraryView>) -> Self {
        let saved = author.is_some();
        let organization = matches!(author, Some(Author::Organization(_)));
        let (family, given, group) = match author {
            Some(Author::Person { family, given }) => (family, given, String::new()),
            Some(Author::Organization(name)) => (String::new(), String::new(), name),
            None => Default::default(),
        };
        Self {
            organization,
            saved,
            family: TextField::new("family", family, window, cx),
            given: TextField::new("given", given, window, cx),
            group: TextField::new("organization", group, window, cx),
        }
    }

    fn author(&self, cx: &App) -> Result<Option<Author>, FormError> {
        let family = self.family.value(cx);
        let given = self.given.value(cx);
        let group = self.group.value(cx);
        let (author, hidden) = if self.organization {
            (
                Author::Organization(group),
                !family.trim().is_empty() || !given.trim().is_empty(),
            )
        } else {
            (Author::Person { family, given }, !group.trim().is_empty())
        };
        form::checked_author(author, self.saved || hidden)
    }
}

struct Editor {
    initial_kind: ReferenceKind,
    kind: ReferenceKind,
    picker: metadata_editor::KindPicker,
    title: TextField,
    key: TextField,
    year: TextField,
    authors: Vec<AuthorFields>,
    collapsed: std::collections::HashSet<inspector::Section>,
    container: TextField,
    doi: TextField,
    pmid: TextField,
    abstract_text: Entity<TextareaState>,
    metadata: metadata_editor::Fields,
    message: Option<&'static str>,
    saving: bool,
}

impl Editor {
    fn new(
        draft: Draft,
        settings: &EditorSettings,
        window: &mut Window,
        cx: &mut Context<LibraryView>,
    ) -> Self {
        let kind = draft.kind.unwrap_or(ReferenceKind::JournalArticle);
        let authors = if draft.authors.is_empty() {
            vec![AuthorFields::new(None, window, cx)]
        } else {
            draft
                .authors
                .into_iter()
                .map(|author| AuthorFields::new(Some(author), window, cx))
                .collect()
        };
        Self {
            initial_kind: kind,
            kind,
            picker: metadata_editor::picker(kind, window, cx),
            title: TextField::new("title-hint", draft.title, window, cx),
            key: TextField::new("key-auto", draft.key, window, cx),
            year: TextField::new("2024", draft.year, window, cx),
            authors,
            collapsed: Default::default(),
            container: TextField::new("", draft.container_title, window, cx),
            doi: TextField::new("10.1234/example", draft.doi, window, cx),
            pmid: TextField::new("12345678", draft.pmid, window, cx),
            metadata: metadata_editor::Fields::new(
                draft.metadata,
                &settings.layout(kind),
                window,
                cx,
            ),
            abstract_text: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .placeholder(label("abstract-hint"))
                    .default_value(draft.abstract_text)
            }),
            message: None,
            saving: false,
        }
    }

    // Key templates use at most one author and no unbounded abstract or metadata.
    fn key_preview(&self, cx: &App, template: &str) -> Option<(&'static str, String)> {
        let key = self.key.value(cx);
        let mut draft = Draft {
            key,
            ..Default::default()
        };
        if draft.key.is_empty() {
            draft.title = self.title.value(cx);
            if draft.title.trim().is_empty() {
                return None;
            }
            draft.year = self.year.value(cx);
            draft.container_title = self.container.value(cx);
            draft.doi = self.doi.value(cx);
            draft.pmid = self.pmid.value(cx);
            for row in &self.authors {
                if let Some(author) = row.author(cx).ok()? {
                    draft.authors.push(author);
                    break;
                }
            }
        }
        naming::preview(&draft, template)
    }

    fn draft(&self, cx: &App) -> Result<Draft, FormError> {
        let mut authors = Vec::new();
        let mut order = Vec::new();
        for (index, fields) in self.authors.iter().enumerate() {
            if let Some(author) = fields.author(cx)? {
                authors.push(author);
                order.push(index);
            }
        }
        let mut metadata = self.metadata.submitted(cx);
        form::link_saved_authors(&mut metadata, &order)?;
        Ok(Draft {
            kind: Some(self.kind),
            title: self.title.value(cx),
            key: self.key.value(cx),
            year: self.year.value(cx),
            authors,
            metadata,
            container_title: self.container.value(cx),
            doi: self.doi.value(cx),
            pmid: self.pmid.value(cx),
            abstract_text: self.abstract_text.read(cx).value().to_string(),
        })
    }

    fn composing(&self, cx: &App) -> bool {
        let composing = |field: &TextField| field.input.read(cx).is_composing();
        [
            &self.title,
            &self.key,
            &self.year,
            &self.container,
            &self.doi,
            &self.pmid,
        ]
        .into_iter()
        .any(composing)
            || self.abstract_text.read(cx).is_composing()
            || self.metadata.composing(cx)
            || self.authors.iter().any(|row| {
                [&row.family, &row.given, &row.group]
                    .into_iter()
                    .any(composing)
            })
    }
}

// Searching or sorting during an edit must never retarget the write.
struct EditSession {
    original: Reference,
    registration: Editor,
}

const NARROW_WIDTH: f32 = 1110.;

struct LibraryView {
    shortcuts: commands::Shortcuts,
    writing: projects::Writing,
    after_save: Option<(unsaved::Subject, unsaved::Leave)>,
    style_session: styles::Session,
    prefs: config::Preferences,
    opened: bool,
    database: PathBuf,
    worker: Option<Worker>,
    editor_settings: EditorSettings,
    editor: Editor,
    editing: Option<EditSession>,
    inspector: Inspector,
    attachments: Option<(ReferenceId, Entity<files::AttachmentPanel>)>,
    verifying_index: bool,
    copying: usize,
    classification: Classification,
    split: std::rc::Rc<std::cell::Cell<Option<gpui::Pixels>>>,
    show_editor: bool,
    search: Entity<InputState>,
    page_input: Entity<InputState>,
    list_scroll: UniformListScrollHandle,
    query: Query,
    results: table::Table,
    feedback: Option<feedback::Flash>,
    layout: layout::Layout,
    list_focus: gpui::FocusHandle,
    selected: Option<ReferenceId>,
    search_error: Option<Failure>,
    unavailable: bool,
}

impl LibraryView {
    fn new(
        database: PathBuf,
        worker: Worker,
        events: async_channel::Receiver<Event>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (prefs, editor_settings, layout) =
            config::Preferences::read_or_warn(&database, window, cx);
        let attachments = config::changes::watch_attachments(&database);
        let listener = cx.spawn(async move |view, cx| {
            while attachments.recv().await.is_ok() {
                if view
                    .update(cx, |this, cx| {
                        this.attachments = None;
                        this.reload_in_place(cx);
                        this.sync_attachments(cx);
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        cx.on_release(move |_, _| drop(listener)).detach();
        let field = prefs.app.search();
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(label(field.labels().1)));
        // Enter is only a search shortcut. Registration requires the save button.
        cx.subscribe_in(&search, window, |this, input, event: &InputEvent, _, cx| {
            if input.read(cx).is_composing() {
                return;
            }
            if matches!(event, InputEvent::PressEnter { .. })
                || (matches!(event, InputEvent::Change) && input.read(cx).value().is_empty())
            {
                this.search(cx);
            }
        })
        .detach();
        let page_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(label(table::jump_hint(prefs.app.paged)))
        });
        cx.subscribe_in(
            &page_input,
            window,
            |this, input, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => this.jump_to_page(cx),
                InputEvent::Change => cx.notify(),
                InputEvent::Focus if !input.read(cx).is_composing() => {
                    input.update(cx, |input, cx| input.select_all(window, cx));
                }
                _ => {}
            },
        )
        .detach();
        cx.spawn_in(window, async move |view, cx| {
            loop {
                let event = events
                    .recv()
                    .await
                    .unwrap_or(Event::OpenFailed(Failure::Storage));
                let disconnected = matches!(event, Event::OpenFailed(_));
                if view
                    .update_in(cx, |this, window, cx| this.handle(event, window, cx))
                    .is_err()
                    || disconnected
                {
                    // Either the window closed or the worker stopped.
                    return;
                }
            }
        })
        .detach();
        // Keep the sender alive until the single library window closes.
        let view = cx.entity();
        let closing = view.clone();
        window.on_window_should_close(cx, move |window, cx| {
            closing.update(cx, |this, cx| this.allow_close(window, cx))
        });
        let library_id = window.window_handle().window_id();
        cx.on_window_closed(move |cx, id| {
            if id != library_id {
                if dock::moved(id, cx) {
                    return;
                }
                view.update(cx, |this, cx| {
                    // The style manager never writes references or changes a search.
                    if this.style_session.closed(id) {
                        cx.notify();
                        return;
                    }
                });
                return;
            }
            let worker = view.update(cx, |this, _| this.worker.take());
            let drained = cx.background_executor().spawn(async move {
                if let Some(worker) = worker
                    && worker.shutdown().is_err()
                {
                    eprintln!("Library worker failed.");
                }
            });
            cx.spawn(async move |cx| {
                drained.await;
                cx.update(|cx| cx.quit());
            })
            .detach();
        })
        .detach();
        let mut this = Self {
            shortcuts: commands::Shortcuts::load(window, cx),
            writing: projects::Writing::default(),
            after_save: None,
            style_session: styles::Session::default(),
            opened: false,
            database,
            worker: Some(worker),
            editor: Editor::new(prefs.library.blank(), &editor_settings, window, cx),
            editor_settings,
            editing: None,
            inspector: Inspector::default(),
            attachments: None,
            verifying_index: false,
            copying: 0,
            classification: Classification::default(),
            split: Default::default(),
            show_editor: false,
            search,
            page_input,
            list_scroll: UniformListScrollHandle::new(),
            query: Query {
                scope: Scope::All,
                pdf: reference_application::PdfFilter::All,
                field,
                term: String::new(),
                sort: prefs.app.sort(),
                offset: 0,
                limit: pagination::PAGE_SIZE,
                generation: 0,
            },
            feedback: None,
            results: table::Table {
                paged: prefs.app.paged,
                ..Default::default()
            },
            prefs,
            layout,
            list_focus: cx.focus_handle().tab_stop(true),
            selected: None,
            search_error: None,
            unavailable: false,
        };
        // Give keyboard-only launches a focus path before the first click.
        this.search.update(cx, |input, cx| input.focus(window, cx));
        this.load(0, cx);
        this
    }

    fn send(&self, command: Command) -> Result<(), Failure> {
        self.worker.as_ref().ok_or(Failure::Storage)?.send(command)
    }

    fn refresh_library(&mut self, cx: &mut Context<Self>) {
        config::changes::changed(&self.database);
        self.attachments = None;
        self.reload_in_place(cx);
        self.sync_attachments(cx);
    }

    fn load(&mut self, offset: u32, cx: &mut Context<Self>) {
        self.request_index(offset, false, cx);
    }

    fn resort(&mut self, cx: &mut Context<Self>) {
        self.request_index(0, true, cx);
    }

    fn request_index(&mut self, offset: u32, reordered: bool, cx: &mut Context<Self>) {
        crate::widgets::dismiss::trace("request");
        self.classification.selection.cancel_delete();
        self.results.restart(&mut self.query.generation, reordered);
        self.query.offset = offset;
        self.results.anchor = None;
        self.results.pending = false;
        self.inspector.refresh(self.selected, self.edit_id());
        self.results.notice = None;
        self.feedback = None;
        self.results.rows.clear();
        self.search_error = self.send(Command::Index(self.query.clone())).err();
        if self.search_error.is_some() {
            self.results.reordering = false;
        }
        if self.search_error.is_some() && self.inspector.pending().is_some() {
            self.inspector.failed();
        }
        cx.notify();
    }

    fn edit_id(&self) -> Option<ReferenceId> {
        self.editing.as_ref().map(|edit| edit.original.id)
    }

    fn attachment_target(&self) -> Option<ReferenceId> {
        if self.query.in_trash() {
            return None;
        }
        self.inspector.panel.attachment_target(self.edit_id())
    }

    fn sync_attachments(&mut self, cx: &mut Context<Self>) {
        let target = self.attachment_target();
        if self.attachments.as_ref().map(|(id, _)| *id) == target {
            return;
        }
        self.attachments = target.map(|id| {
            let panel = cx.new(|cx| files::AttachmentPanel::new(self.database.clone(), id, cx));
            cx.subscribe(&panel, move |this, _, event, cx| match event {
                files::AttachmentsChanged::Started => this.copying += 1,
                files::AttachmentsChanged::Finished(saved) => {
                    this.copying = this.copying.saturating_sub(1);
                    if *saved {
                        config::changes::changed(&this.database);
                        schedule_index(
                            &this.database,
                            crate::services::semantic::jobs::Change::Attachment(id),
                        );
                        this.reload_in_place(cx);
                    } else {
                        this.results.notice = Some("attachment-failure");
                        cx.notify();
                    }
                }
            })
            .detach();
            (id, panel)
        });
    }

    fn open_files(&self, cx: &mut Context<Self>) {
        let selected = self.attachment_target().or_else(|| {
            self.selected.filter(|&id| {
                !self.query.in_trash() && self.results.ready && self.results.rank(id).is_some()
            })
        });
        files::open_for_library(self.database.clone(), selected, Some(cx.weak_entity()), cx);
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        if !self.search.read(cx).is_composing() {
            self.query.term = self.search_text(cx);
            self.load(0, cx);
        }
    }

    fn page_target(&self, cx: &App) -> Option<u32> {
        let page = self.results.current()?;
        let input = self.page_input.read(cx);
        if input.is_composing() {
            return None;
        }
        table::jump_target(page.paged, &input.value(), page.total())
    }

    fn jump_to_page(&mut self, cx: &mut Context<Self>) {
        if let Some(offset) = self.page_target(cx) {
            self.reveal(offset as usize, ScrollStrategy::Top, cx);
        }
    }

    fn available_width(&self, window: &Window) -> gpui::Pixels {
        self.split
            .get()
            .unwrap_or_else(|| window.viewport_size().width)
    }

    fn narrow(&self, window: &Window) -> bool {
        self.available_width(window) < px(NARROW_WIDTH)
    }

    fn shortcut(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_prompt()
            || window.has_active_dialog(cx)
            || event.prefer_character_input
            || self.search.read(cx).is_composing()
            || self.page_input.read(cx).is_composing()
            || self.editor.composing(cx)
            || self
                .classification
                .form
                .as_ref()
                .is_some_and(|form| form.input.read(cx).is_composing())
        {
            self.cancel_chord(cx);
            return;
        }
        if self.mapped_key(event, window, cx) || self.table_key(event, window, cx) {
            window.prevent_default();
            cx.stop_propagation();
        }
    }

    fn request_detail(&mut self, id: ReferenceId, intent: Intent) {
        if let Some(id) = self.inspector.request(id, intent) {
            self.send_detail(id);
        }
    }

    fn send_detail(&mut self, id: ReferenceId) {
        if self
            .send(Command::Detail {
                generation: self.query.generation,
                id,
            })
            .is_err()
        {
            self.inspector.failed();
            self.results.notice = Some("action-failed");
        }
    }

    fn show_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.query.in_trash() || self.editor.saving {
            return;
        }
        self.show_editor = true;
        // A changed editor remains available even when previewing a different work.
        if let Some(edit) = &self.editing
            && self.selected != Some(edit.original.id)
            && !self.editor.composing(cx)
            && !self.editor.changed_from(&edit.original, cx)
        {
            self.reset_editor(window, cx);
        }
        if let Some(id) = self.selected {
            self.request_detail(id, Intent::Preview);
        } else if self.editing.is_some() {
            self.inspector.show(Panel::Editing);
        } else {
            self.inspector.show(Panel::Registration);
        }
        self.sync_attachments(cx);
        cx.notify();
    }

    fn new_registration(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing.is_some() || self.editor.saving {
            return;
        }
        self.selected = None;
        self.results.picks = scrinium_model::picks::Picks::default();
        self.inspector.show(Panel::Registration);
        self.editor.collapsed.remove(&inspector::Section::Basic);
        self.sync_attachments(cx);
        self.close_project_tab();
        self.reveal_inspector(cx);
        self.editor
            .title
            .input
            .update(cx, |field, cx| field.focus(window, cx));
        cx.notify();
    }

    fn resume_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = &self.editing else { return };
        if self.editor.composing(cx) {
            self.results.notice = Some("feedback-edit-composing");
            cx.notify();
            return;
        }
        let id = edit.original.id;
        self.results.notice = Some("feedback-editing");
        if let Some(rank) = self.results.rank(id) {
            self.selected = Some(id);
            if !self.results.picks.contains(id) {
                self.results.picks.pick(&[id], 0, false, false);
            }
            self.reveal(rank, ScrollStrategy::Nearest, cx);
        } else {
            self.selected = None;
        }
        self.close_project_tab();
        self.reveal_inspector(cx);
        self.inspector.show(Panel::Editing);
        self.editor.collapsed.remove(&inspector::Section::Basic);
        self.sync_attachments(cx);
        self.editor
            .title
            .input
            .update(cx, |field, cx| field.focus(window, cx));
        cx.notify();
    }

    fn cancel_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.request_leave(unsaved::Leave::Editor, window, cx);
    }

    fn begin_edit(&mut self, id: ReferenceId, window: &mut Window, cx: &mut Context<Self>) {
        if self.query.in_trash()
            || self.editor.saving
            || self.unavailable
            || self.classification.busy()
        {
            return;
        }
        let composing = self.editor.composing(cx);
        match inspector::edit_request(id, self.edit_id(), composing) {
            inspector::EditRequest::Open => {}
            inspector::EditRequest::Resume => return self.resume_edit(window, cx),
            inspector::EditRequest::Blocked(reason) => {
                // Expose Resume even on narrow layouts without changing the selection.
                if !composing {
                    self.close_project_tab();
                    self.reveal_inspector(cx);
                }
                self.results.notice = Some(reason);
                cx.notify();
                return;
            }
        }
        if !self.results.ready || self.results.rank(id).is_none() {
            return;
        }
        self.selected = Some(id);
        if !self.results.picks.contains(id) {
            self.results.picks.pick(&[id], 0, false, false);
        }
        self.close_project_tab();
        self.reveal_inspector(cx);
        self.request_detail(id, Intent::Edit);
        cx.notify();
    }

    fn open_detail(&mut self, original: Reference, window: &mut Window, cx: &mut Context<Self>) {
        let id = original.id;
        let editor = Editor::new(Draft::from(&original), &self.editor_settings, window, cx);
        editor.key.input.update(cx, |input, cx| {
            input.set_placeholder(label("key-id-only"), window, cx);
        });
        editor
            .title
            .input
            .update(cx, |input, cx| input.focus(window, cx));
        self.inspector.show(Panel::Editing);
        self.results.notice = Some("feedback-editing");
        self.editing = Some(EditSession {
            original,
            registration: std::mem::replace(&mut self.editor, editor),
        });
        self.selected = Some(id);
        self.show_editor = true;
        cx.notify();
    }

    fn reset_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.inspector.show(Panel::Registration);
        self.editor = match self.editing.take() {
            Some(edit) => {
                let mut editor = edit.registration;
                editor
                    .metadata
                    .sync(&self.editor_settings.layout(editor.kind), window, cx);
                editor
            }
            None => Editor::new(
                self.prefs.library.blank(),
                &self.editor_settings,
                window,
                cx,
            ),
        };
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        if self.query.in_trash()
            || self.editor.saving
            || self.unavailable
            || self.editor.composing(cx)
        {
            return;
        }
        let proposed = self.editor.draft(cx).and_then(|draft| draft.parse());
        match &proposed {
            Err(FormError::Author) => {
                self.editor.collapsed.remove(&inspector::Section::Authors);
            }
            Err(_) => {
                self.editor.collapsed.remove(&inspector::Section::Basic);
            }
            Ok(_) => {}
        }
        self.editor.message = match proposed {
            Err(FormError::Title) => Some("invalid-title"),
            Err(FormError::Key) => Some("invalid-key"),
            Err(FormError::Year) => Some("invalid-year"),
            Err(FormError::Author) => Some("invalid-author"),
            Ok((key, work)) => {
                let command = match &self.editing {
                    Some(edit) => Command::Edit {
                        original: Box::new(edit.original.clone()),
                        label: key,
                        work,
                    },
                    None => Command::Register {
                        key,
                        work,
                        key_template: self.prefs.library.key_template.clone(),
                    },
                };
                if self.send(command).is_ok() {
                    self.editor.saving = true;
                    None
                } else {
                    Some("failed")
                }
            }
        };
        cx.notify();
    }

    fn handle(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        if let Event::Edited(Ok(id)) = &event {
            self.project_edited(*id, cx);
        }
        let resume = self.finished_save(&event);
        match event {
            Event::Registered(Ok(id)) | Event::Edited(Ok(id)) => {
                schedule_index(
                    &self.database,
                    crate::services::semantic::jobs::Change::Paper(id),
                );
                config::changes::changed(&self.database);
                let message = if self.editing.is_some() {
                    "edited"
                } else {
                    "saved"
                };
                self.reset_editor(window, cx);

                self.selected = Some(id);
                self.results.picks.pick(&[id], 0, false, false);
                // The user may have started another search while saving.
                self.load(self.query.offset, cx);
                self.results.notice = Some(message);
            }
            Event::Registered(Err(error)) | Event::Edited(Err(error)) => {
                self.editor.saving = false;
                self.editor.message = Some(match error {
                    Failure::DuplicateKey => "duplicate",
                    Failure::InvalidKey => "invalid-key",
                    Failure::InvalidTitle => "invalid-title",
                    Failure::Storage
                    | Failure::Backup
                    | Failure::EditedPdf
                    | Failure::Busy
                    | Failure::InvalidName
                    | Failure::DuplicateName => error.message("failed"),
                    Failure::Conflict => "conflict",
                    Failure::NotFound => "not-found",
                });
                if matches!(error, Failure::Conflict | Failure::NotFound) {
                    self.load(self.query.offset, cx);
                }
                self.results.notice = self.editor.message;
            }
            Event::Cleanup(count) => {
                let warning = match count {
                    Ok(n) => crate::i18n::cleanup_warning(n),
                    Err(_) => label("cleanup-unreadable").to_owned(),
                };
                window.push_notification(
                    crate::ui::feedback::Toast::warning(warning).autohide(false),
                    cx,
                );
            }
            Event::LabelSaved(result) => self.action_done(result.map(|_| ()), cx),
            // Refresh removes departed rows while preserving newer checks.
            Event::MembershipSet(result) | Event::TrashChanged(result) => {
                self.action_done(result, cx)
            }

            Event::Index { generation, result } if generation == self.query.generation => {
                let reordered = self.results.reordering;
                self.results.reordering = false;
                if let Ok(index) = result {
                    if reordered
                        && self.query.sort == reference_application::SearchSort::Registration
                    {
                        self.results.notice = Some("feedback-sorted");
                    }
                    if !self.opened {
                        self.on_opened(window, cx);
                    }
                    self.classification.labels = index.labels;
                    self.layout.order_labels(&mut self.classification.labels);
                    self.results.ids = index.ids;
                    self.results.ready = true;
                    self.results.picks.retain(&self.results.ids);
                    let rank = self.selected.and_then(|id| self.results.rank(id));
                    if rank.is_none() {
                        self.selected = None;
                    }
                    let (start, strategy) = if let Some(anchor) = self.results.anchor.take() {
                        (anchor.resolve(&self.results.ids), ScrollStrategy::Top)
                    } else {
                        let start = rank.unwrap_or_else(|| {
                            pagination::clamp_offset(self.query.offset, self.results.total())
                                as usize
                        });
                        (start, ScrollStrategy::Center)
                    };
                    self.list_scroll = UniformListScrollHandle::new();
                    self.classification.selection.clear();
                    self.page_input
                        .update(cx, |input, cx| input.set_value("", window, cx));
                    self.reveal(start, strategy, cx);
                    if !self.query.in_trash() {
                        self.inspector.refresh(self.selected, self.edit_id());
                        if let Some((id, intent)) = self.inspector.pending() {
                            self.request_detail(id, intent);
                        }
                    }
                } else {
                    if matches!(self.inspector.panel, Panel::Loading(..)) {
                        self.inspector.failed();
                    }
                    self.search_error = result.err();
                }
            }
            Event::Rows {
                generation,
                start,
                result,
            } if generation == self.query.generation => {
                self.results.pending = false;
                if let Ok(rows) = result {
                    if !self.results.wanted(start, rows.len()) {
                        self.fetch_visible(cx);
                        return;
                    }
                    let links = rows
                        .iter()
                        .flat_map(|row| row.labels.iter().map(move |&label| (row.id, label)))
                        .collect();
                    let trash = rows.iter().filter_map(|row| row.trash).collect();
                    self.classification.selection.refresh(
                        rows.iter().map(|row| row.id),
                        links,
                        trash,
                    );
                    self.results.start = start;
                    self.results.rows = rows;
                    self.fetch_visible(cx);
                } else {
                    self.search_error = result.err();
                    self.results.ready = false;
                }
            }
            Event::Detail {
                generation,
                id,
                result,
            } if generation == self.query.generation => match self.inspector.receive(id) {
                Reply::Ignore => return,
                Reply::Fetch(next) => self.send_detail(next),
                Reply::Open(intent) => {
                    if self.selected.or_else(|| self.edit_id()) != Some(id)
                        || self.query.in_trash()
                        || self.editor.saving
                    {
                        self.inspector.show(if self.editing.is_some() {
                            Panel::Editing
                        } else {
                            Panel::Registration
                        });
                    } else if let Ok(Some(saved)) = result {
                        if intent == Intent::Edit && self.editing.is_none() {
                            self.open_detail(*saved, window, cx);
                        } else {
                            self.inspector.show(Panel::Preview(Preview::new(&saved)));
                        }
                    } else {
                        self.results.notice = Some(match result {
                            Err(error) => error.message("action-failed"),
                            Ok(_) => "not-found",
                        });
                        self.inspector.failed();
                    }
                }
            },
            Event::Published { request, result } => self.published(request, result, window, cx),
            Event::Keys { request, result }
                if self.results.ready
                    && request.matches(
                        style_clipboard::copies(cx),
                        self.query.generation,
                        self.results.picks.ids(),
                    ) =>
            {
                match result {
                    Ok(keys) => self.write_keys(keys, request, cx),
                    Err(error) => self.results.notice = Some(error.message("action-failed")),
                }
            }
            #[cfg(test)]
            Event::Searched { .. } => return,
            Event::Index { .. }
            | Event::Rows { .. }
            | Event::Detail { .. }
            | Event::Keys { .. } => return,
            Event::OpenFailed(error) => {
                self.unavailable = true;
                self.search_error = Some(error);
                self.classification.pending = None;
                if self.editor.saving {
                    self.editor.saving = false;
                    self.editor.message = Some("failed");
                }
            }
        }
        self.sync_attachments(cx);
        cx.notify();
        if let Some(intent) = resume {
            self.request_leave(intent, window, cx);
        }
    }
}

fn launch() -> Result<(), &'static str> {
    #[cfg(target_os = "linux")]
    if std::env::var_os("GPUI_HEADLESS").is_some()
        || !["WAYLAND_DISPLAY", "DISPLAY"]
            .iter()
            .any(|key| std::env::var_os(key).is_some_and(|s| !s.is_empty()))
    {
        return Err("A Wayland or X11 session is required.");
    }
    let mut args = std::env::args_os().skip(1);
    let first = args.next();
    let existing = first.as_ref().is_some_and(|arg| arg == "--open-existing");
    let path = if existing {
        Some(PathBuf::from(args.next().ok_or("Missing library path.")?))
    } else {
        first.map(PathBuf::from)
    };
    gpui_kit::application()
        .with_quit_mode(gpui::QuitMode::Explicit)
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            prompt::install(cx);
            crate::ui::dismiss::protect_composition(cx);
            style_clipboard::init(cx);
            // Use the monochrome glyph pass on Windows to avoid invisible subpixel text.
            #[cfg(target_os = "windows")]
            cx.set_text_rendering_mode(gpui::TextRenderingMode::Grayscale);
            let preferences = config::app().unwrap_or_default();
            preferences.language.install();
            theme::install(&preferences, cx);
            match path {
                Some(path) if existing => libraries::startup_existing(path, cx),
                path => libraries::startup(path, cx),
            }
        });
    Ok(())
}

fn open_library(path: PathBuf, cx: &mut App) {
    let Ok((worker, events)) =
        Worker::start(path.clone(), crate::services::publishing::publish, |db| {
            if config::app()
                .map_err(|_| Failure::Backup)?
                .backup
                .before_bulk_delete
            {
                backups::before_change(db).map_err(|_| Failure::Backup)?;
            }
            Ok(())
        })
    else {
        eprintln!("Library worker unavailable.");
        cx.quit();
        return;
    };
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1310.), px(780.)),
            cx,
        ))),
        window_min_size: Some(size(px(930.), px(640.))),
        ..crate::ui::window_options()
    };
    let opening = gpui_kit::open_window(options, cx, move |window, cx| {
        window.set_window_title(&format!("Scrinium Bib - {}", path.display()));
        let library = cx.new(|cx| LibraryView::new(path, worker, events, window, cx));
        let bars = view::workspace_bars(&library, cx);
        dock::main(library, bars, window, cx)
    });
    cx.spawn(async move |_| {
        if opening.await.is_err() {
            eprintln!("Window unavailable.");
            std::process::exit(1);
        }
    })
    .detach();
}

pub(super) fn run() {
    if std::env::args_os()
        .nth(1)
        .is_some_and(|a| a == word_pages::FLAG)
    {
        if word_pages::worker().is_err() {
            std::process::exit(2);
        }
        return;
    }
    #[cfg(debug_assertions)]
    if std::env::args_os()
        .nth(1)
        .is_some_and(|a| a == "--word-docx-check")
    {
        let paths = std::env::args_os()
            .skip(2)
            .map(PathBuf::from)
            .collect::<Vec<_>>();
        if let [path, dir, mode] = paths.as_slice()
            && mode == std::path::Path::new("--draft")
        {
            match word_panel::exercise::draft(path, dir) {
                Ok(()) => return,
                Err(error) => eprintln!("Draft exercise failed: {error}"),
            }
        }
        if let [path, dir] = paths.as_slice()
            && word_panel::exercise(path, dir).is_ok()
        {
            return;
        }
        std::process::exit(2);
    }
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--licenses-json")
    {
        if let Err(error) = licenses::export() {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--check-citation-styles")
    {
        if let Err(message) = style_smoke::run() {
            eprintln!("{message}");
            std::process::exit(1);
        }
        return;
    }
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--pdf-render-worker")
    {
        viewer::render_worker();
        return;
    }
    // A retired integration must never create a database named after its flag.
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg != "--open-existing" && arg.as_encoded_bytes().starts_with(b"--"))
    {
        std::process::exit(2);
    }
    if let Err(message) = launch() {
        eprintln!("{message}");
        std::process::exit(1);
    }
}

fn brand_image() -> std::sync::Arc<gpui::Image> {
    use std::sync::{Arc, OnceLock};
    static IMAGE: OnceLock<Arc<gpui::Image>> = OnceLock::new();
    IMAGE
        .get_or_init(|| {
            let png = include_bytes!("../../../../assets/scrinium-bib.png");
            Arc::new(gpui::Image::from_bytes(
                gpui::ImageFormat::Png,
                png.to_vec(),
            ))
        })
        .clone()
}

fn window_options() -> WindowOptions {
    WindowOptions {
        app_id: Some("scrinium-bib".into()),
        #[cfg(target_os = "linux")]
        icon: application_icon(),
        ..WindowOptions::default()
    }
}

#[cfg(target_os = "linux")]
fn application_icon() -> Option<std::sync::Arc<image::RgbaImage>> {
    use std::sync::{Arc, OnceLock};
    static ICON: OnceLock<Option<Arc<image::RgbaImage>>> = OnceLock::new();
    ICON.get_or_init(|| {
        match image::load_from_memory_with_format(&brand_image().bytes, image::ImageFormat::Png) {
            Ok(img) => Some(Arc::new(img.into_rgba8())),
            Err(error) => {
                eprintln!("Application icon unavailable: {error}");
                None
            }
        }
    })
    .clone()
}

#[test]
#[cfg(target_os = "linux")]
fn application_icon_is_shared_between_x11_windows() -> Result<(), &'static str> {
    let one = window_options();
    let icon = one.icon.ok_or("missing window icon")?;
    assert_eq!(one.app_id.as_deref(), Some("scrinium-bib"));
    assert_eq!(icon.dimensions(), (128, 128));
    assert_eq!(icon.get_pixel(0, 0).0[3], 0);
    assert!(std::sync::Arc::ptr_eq(
        &icon,
        &window_options().icon.ok_or("missing second icon")?
    ));
    Ok(())
}

fn decode_index(
    bytes: &[u8],
    stop: &std::sync::atomic::AtomicBool,
) -> Result<Vec<String>, crate::services::semantic::pdf::Decode> {
    use crate::services::semantic::pdf;
    {
        viewer::extract_pages(bytes, stop).map_err(|error| match error {
            viewer::Failure::Locked => pdf::Decode::Locked,
            viewer::Failure::Stopped => pdf::Decode::Stopped,
            _ => pdf::Decode::Failed,
        })
    }
}
fn schedule_index(path: &std::path::Path, change: crate::services::semantic::jobs::Change) {
    crate::services::semantic::jobs::enqueue(path, change, decode_index);
}
