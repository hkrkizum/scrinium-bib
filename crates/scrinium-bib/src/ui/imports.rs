//! Preview and confirm a transfer without blocking the library window.
mod lookup;
mod profiles;
mod reconcile;

use self::lookup::Lookup;
use crate::ui::theme::rgb;
use gpui::{
    Bounds, Context, Div, Entity, EventEmitter, FontWeight, PathPromptOptions, Window,
    WindowBounds, WindowOptions, div, prelude::*, px, size, uniform_list,
};
use gpui_kit::component::{
    Disableable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    v_flex,
};
use reference_domain::{Author, Bibliography, ReferenceId};
use reference_import::Format;
use reference_storage::{
    StorageError,
    transfer::{self, Action, Preview, PreviewRow, Selections, Status, Summary},
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use crate::ui::{LibraryView, config, label, presets::Presets, theme::ACCENT};

const LINE: u32 = 0xdce3e8;
const MUTED: u32 = 0x566976;
const WARNING: u32 = crate::ui::theme::ERROR;
const FORMATS: [(&str, Format); 4] = [
    ("NBIB", Format::Nbib),
    ("EndNote XML", Format::EndNoteXml),
    ("RIS", Format::Ris),
    ("BibTeX", Format::BibTex),
];

struct ImportEvents;

enum Applied {
    Complete(Summary, bool, Duration),
    Failed(&'static str),
}

impl EventEmitter<Applied> for ImportEvents {}

pub(super) fn open_import(db: PathBuf, library: &Window, cx: &mut Context<LibraryView>) {
    let events = cx.new(|_| ImportEvents);
    cx.subscribe_in(&events, library, |this, _, applied, window, cx| {
        // Individual records may already be durable even after an error.
        this.refresh_library(cx);
        let prefs = &this.prefs.app;
        let notice = match applied {
            Applied::Complete(summary, stopped, elapsed) => import_notice(
                summary,
                *stopped,
                *elapsed,
                prefs.notifications,
                prefs.import_threshold_seconds,
            ),
            Applied::Failed(message) => Some(("import-incomplete", label(message).to_owned())),
        };
        if let Some((title, message)) = notice {
            let toast = match title {
                "import-done" => crate::ui::feedback::Toast::success(message),
                "import-incomplete" => crate::ui::feedback::Toast::error(message),
                _ => crate::ui::feedback::Toast::warning(message),
            };
            // Do not let a foreground import window hide a five-second toast.
            let active = window.is_window_active();
            window.push_notification(toast.title(label(title)).autohide(active), cx);
        }
    })
    .detach();
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1110.), px(720.)),
            cx,
        ))),
        window_min_size: Some(size(px(880.), px(580.))),
        ..crate::ui::window_options()
    };
    let task = gpui_kit::open_window(options, cx, move |window, cx| {
        window.set_window_title(label("import-title"));
        cx.new(|cx| ImportView::new(db, events, window, cx))
    });
    crate::ui::feedback::observe_window(
        cx.weak_entity(),
        crate::policy::keymap::Action::Import,
        task,
        cx,
    );
}

// First option is the default. Only an explicit decision may replace a record.
fn choices(status: Status) -> &'static [Action] {
    match status {
        Status::New => &[Action::Insert, Action::Skip],
        Status::Existing => &[Action::Keep, Action::Skip],
        Status::Changed => &[Action::Skip, Action::Keep, Action::Update],
        Status::Ambiguous | Status::KeyConflict | Status::Merged => {
            &[Action::Skip, Action::Separate]
        }
        Status::Trashed | Status::Invalid => &[Action::Skip],
    }
}

fn source_id(file: &Path, name: &str) -> String {
    match name.trim() {
        "" => file
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .into(),
        given => given.into(),
    }
}

fn may_apply(actions: &[Action], confirmed: bool) -> bool {
    actions.iter().any(|a| *a != Action::Skip) && (confirmed || !changes_existing(actions))
}

fn changes_existing(actions: &[Action]) -> bool {
    actions
        .iter()
        .any(|a| matches!(a, Action::Update | Action::Reconcile))
}

fn status_text(status: Status) -> &'static str {
    label(match status {
        Status::New => "import-new",
        Status::Existing => "import-existing",
        Status::Changed => "import-changed",
        Status::Ambiguous => "import-ambiguous",
        Status::Merged => "import-merged",
        Status::Trashed => "import-trashed",
        Status::Invalid => "import-invalid",
        Status::KeyConflict => "import-conflict",
    })
}

fn action_text(action: Action) -> &'static str {
    label(match action {
        Action::Skip => "import-skip",
        Action::Keep => "import-keep",
        Action::Update => "import-update",
        Action::Reconcile => return reconcile::text("action"),
        Action::Separate => "import-separate",
        Action::Insert => "import-insert",
    })
}

enum Request {
    Lookup(Lookup),
    Preview {
        file: PathBuf,
        format: Format,
        source: String,
        root: Option<PathBuf>,
        resume: Option<i64>,
    },
    Apply(Arc<Preview>, Vec<Action>, Selections),
    History,
    Original(ReferenceId),
}

enum Reply {
    Preview(Arc<Preview>),
    Completed(Summary),
    AttachmentChanged(String),
    History(Vec<Summary>),
    Original(ReferenceId, Option<String>),
}

fn import_error(error: StorageError, fallback: &'static str) -> &'static str {
    if error.is_busy() {
        if fallback == "import-write-error" {
            "import-busy"
        } else {
            "database-busy"
        }
    } else if matches!(error, StorageError::ImportTargetChanged) {
        "import-target-changed"
    } else if error.is_stale_import() {
        "import-stale"
    } else {
        fallback
    }
}

impl Request {
    fn run(
        self,
        db: &Path,
        cancel: &AtomicBool,
        progress: async_channel::Sender<usize>,
    ) -> Result<Reply, &'static str> {
        match self {
            Self::Lookup(query) => {
                let options = config::library(db).map_err(|_| "preset-unavailable")?;
                query
                    .fetch(db, &options.key_template)
                    .map(|p| Reply::Preview(Arc::new(p)))
            }
            Self::Preview {
                file,
                format,
                source,
                root,
                resume,
            } => {
                let options = config::library(db).map_err(|_| "preset-unavailable")?;
                let plan = transfer::preview_named(
                    db,
                    &file,
                    format,
                    &source,
                    root.as_deref(),
                    &options.key_template,
                    &options.pdf_template,
                )
                .map_err(|error| import_error(error, "import-read-error"))?;
                let plan = match resume {
                    None => plan,
                    Some(batch) => plan.resume(batch).map_err(|error| {
                        if error.is_busy() {
                            "database-busy"
                        } else {
                            "recovery36-source-mismatch"
                        }
                    })?,
                };
                Ok(Reply::Preview(Arc::new(plan)))
            }
            Self::Apply(plan, actions, fields) => {
                let count = actions
                    .iter()
                    .filter(|&&action| action != Action::Skip)
                    .count();
                plan.check_destination(db)
                    .map_err(|error| import_error(error, "import-write-error"))?;
                let _operation = crate::services::backups::before_import(db, count)
                    .map_err(|_| "profile-backup-error")?;
                let result =
                    transfer::apply_with_fields(db, &plan, &actions, &fields, cancel, |count| {
                        // Intermediate counts can be dropped while the UI is busy.
                        let _ = progress.try_send(count);
                    });
                match result {
                    Ok(summary) => {
                        super::schedule_index(
                            db,
                            crate::services::semantic::jobs::Change::Import(summary.batch, -1),
                        );
                        Ok(Reply::Completed(summary))
                    }
                    Err(StorageError::ImportAttachmentChanged { row, slot }) => {
                        let path = plan
                            .rows
                            .get(row)
                            .and_then(|r| r.record.attachments.get(slot))
                            .ok_or("import-stale")?;
                        Ok(Reply::AttachmentChanged(format!("#{}  {path}", row + 1)))
                    }
                    Err(error) => Err(import_error(error, "import-write-error")),
                }
            }
            Self::Original(id) => transfer::original(db, id)
                .map(|text| Reply::Original(id, text))
                .map_err(|error| import_error(error, "import-original-error")),
            Self::History => transfer::history(db)
                .map(Reply::History)
                .map_err(|error| import_error(error, "import-history-error")),
        }
    }
}

struct ImportView {
    db: PathBuf,
    events: Entity<ImportEvents>,
    profiles: Presets<config::ImportProfile>,
    review_root: bool,
    file: Entity<InputState>,
    lookup_mode: bool,
    identifier: Entity<InputState>,
    source: Entity<InputState>,
    root: Entity<InputState>,
    format: Format,
    plan: Option<Arc<Preview>>,
    actions: Vec<Action>,
    fields: Selections,
    selected: usize,
    previous: Option<(ReferenceId, String)>,
    counts: Counts,
    history: Vec<Summary>,
    message: &'static str,
    changed_pdf: Option<String>,
    confirm: bool,
    busy: bool,
    applying: Option<Arc<AtomicBool>>,
    progress: usize,
}

impl ImportView {
    fn new(
        db: PathBuf,
        events: Entity<ImportEvents>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut input = |key| cx.new(|cx| InputState::new(window, cx).placeholder(label(key)));
        let file = input("import-path-hint");
        let source = input("import-source-hint");
        let root = input("import-root-hint");
        let identifier = input("lookup-hint");
        cx.subscribe_in(&identifier, window, |this, _, event: &InputEvent, _, cx| {
            if this.lookup_mode && matches!(event, InputEvent::Change) {
                this.message = "";
                cx.notify();
            }
        })
        .detach();
        cx.subscribe_in(&root, window, |this, _, event: &InputEvent, _, cx| {
            if this.review_root && matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        let closing = cx.entity();
        window.on_window_should_close(cx, move |_, cx| closing.read(cx).applying.is_none());
        crate::ui::dismiss::on_escape(window, cx, |this, window, cx| {
            if this.applying.is_some() {
                return;
            }
            if this.profiles.cancel() {
                cx.notify();
            } else {
                window.remove_window();
            }
        });
        Self {
            profiles: Presets::new(&db, window, cx),
            review_root: false,
            lookup_mode: false,
            identifier,
            db,
            events,
            file,
            source,
            root,
            format: Format::Nbib,
            plan: None,
            actions: Vec::new(),
            fields: Selections::new(),
            selected: 0,
            previous: None,
            history: Vec::new(),
            counts: Counts::default(),
            message: "",
            changed_pdf: None,
            confirm: false,
            busy: false,
            applying: None,
            progress: 0,
        }
    }

    fn browse(&mut self, root: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.busy = true;
        cx.notify();
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: !root,
            directories: root,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = paths.await;
            // Closing the preview discards a pending picker response.
            let _ = view.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.first()
                            && let Some(s) = path.to_str()
                        {
                            let input = if root { &this.root } else { &this.file };
                            input.update(cx, |input, cx| input.set_value(s.to_owned(), window, cx));
                            if root {
                                this.review_root = false;
                            } else {
                                let extension = path
                                    .extension()
                                    .and_then(|s| s.to_str())
                                    .unwrap_or_default()
                                    .to_ascii_lowercase();
                                this.format = match extension.as_str() {
                                    "nbib" => Format::Nbib,
                                    "xml" => Format::EndNoteXml,
                                    "ris" => Format::Ris,
                                    "bib" | "bibtex" => Format::BibTex,
                                    _ => this.format,
                                };
                            }
                            this.message = "";
                        } else {
                            this.message = "import-picker-error";
                        }
                    }
                    Ok(Ok(None)) => {}
                    _ => this.message = "import-picker-error",
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn preview(&mut self, resume: Option<i64>, cx: &mut Context<Self>) {
        if self.needs_root_review(cx) || self.composing(cx) || self.profiles.composing(cx) {
            return;
        }
        let file = PathBuf::from(self.file.read(cx).value().trim());
        if file.as_os_str().is_empty() {
            self.message = "import-path-hint";
            cx.notify();
            return;
        }
        let source = source_id(&file, &self.source.read(cx).value());
        let root = PathBuf::from(self.root.read(cx).value().trim());
        self.start(
            Request::Preview {
                file,
                source,
                format: self.format,
                root: (!root.as_os_str().is_empty()).then_some(root),
                resume,
            },
            cx,
        );
    }

    fn apply(&mut self, cx: &mut Context<Self>) {
        let Some(plan) = &self.plan else {
            return;
        };
        if plan.conflicting_targets(&self.actions).is_some() {
            return;
        }
        if !may_apply(&self.actions, self.confirm) {
            self.confirm = changes_existing(&self.actions);
            cx.notify();
            return;
        }
        self.start(
            Request::Apply(plan.clone(), self.actions.clone(), self.fields.clone()),
            cx,
        );
    }

    fn start(&mut self, request: Request, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.message = "";
        self.changed_pdf = None;
        self.progress = 0;
        self.confirm = false;
        let cancel = Arc::new(AtomicBool::new(false));
        let applying = matches!(request, Request::Apply(..));
        let started = Instant::now();
        if applying {
            self.applying = Some(cancel.clone());
        }
        let db = self.db.clone();
        let (tx, rx) = async_channel::bounded(1);
        let job = cx.background_spawn(async move { request.run(&db, &cancel, tx) });
        cx.spawn(async move |view, cx| {
            while let Ok(progress) = rx.recv().await {
                if view
                    .update(cx, |this, cx| {
                        this.progress = progress;
                        cx.notify();
                    })
                    .is_err()
                {
                    return;
                }
            }
            let result = job.await;
            // A closed preview window no longer needs the read result.
            let _ = view.update(cx, |this, cx| {
                this.busy = false;
                let stopped = this
                    .applying
                    .take()
                    .is_some_and(|flag| flag.load(Ordering::Relaxed));
                match result {
                    Ok(Reply::Preview(plan)) => {
                        this.actions = plan.rows.iter().map(|r| choices(r.status)[0]).collect();
                        this.fields.clear();
                        this.counts =
                            Counts::from_rows(plan.rows.iter().map(|r| (r.status, r.missing)));
                        this.counts.conflicts =
                            plan.rows.iter().filter(|r| r.identifier_conflict()).count();
                        this.plan = Some(plan);
                        this.history.clear();
                    }
                    Ok(Reply::AttachmentChanged(file)) => {
                        this.reset();
                        this.message = "import-pdf-changed";
                        this.changed_pdf = Some(file);
                        this.events
                            .update(cx, |_, cx| cx.emit(Applied::Failed("import-pdf-changed")));
                    }
                    Ok(Reply::Completed(summary)) => {
                        this.reset();
                        this.message = completion_label(summary.pending + summary.missing, stopped);
                        this.events.update(cx, |_, cx| {
                            cx.emit(Applied::Complete(
                                summary.clone(),
                                stopped,
                                started.elapsed(),
                            ))
                        });
                        this.history = vec![summary];
                    }
                    Ok(Reply::Original(id, text)) => {
                        this.previous = Some((
                            id,
                            text.unwrap_or_else(|| label("import-original-none").into()),
                        ));
                    }
                    Ok(Reply::History(history)) => {
                        if history.is_empty() {
                            this.message = "import-history-empty";
                        }
                        this.history = history;
                    }
                    Err(message) if !applying && this.plan.is_some() => {
                        this.message = message;
                    }
                    Err(message) => {
                        this.reset();
                        this.message = message;
                        if applying {
                            this.events
                                .update(cx, |_, cx| cx.emit(Applied::Failed(message)));
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn reset(&mut self) {
        self.plan = None;
        self.previous = None;
        self.selected = 0;
        self.actions.clear();
        self.fields.clear();
        self.confirm = false;
        self.message = "";
    }
}
fn format_name(format: Format) -> &'static str {
    FORMATS
        .iter()
        .find_map(|&(name, f)| (f == format).then_some(name))
        .unwrap_or_default()
}

fn caption(key: &'static str) -> Div {
    div()
        .text_size(px(13.))
        .text_color(rgb(MUTED))
        .child(label(key))
}

fn button(key: &'static str) -> Button {
    Button::new(key).small().label(label(key))
}

fn mismatch_notice(count: usize) -> Option<String> {
    (count > 0).then(|| {
        format!(
            "{} {count} {}",
            label("import-mismatch"),
            label("import-mismatch-action")
        )
    })
}

fn summary(row: &Summary) -> Div {
    let stats = [
        ("import-total", row.total),
        ("import-new", row.added),
        ("import-matched", row.matched),
        ("import-updated", row.updated),
        ("import-review", row.review),
        ("import-failed", row.failed),
        ("recovery36-skipped", row.skipped),
        ("import-pending", row.pending),
        ("import-attached", row.attached),
        ("import-missing", row.missing),
    ];
    h_flex()
        .gap_3()
        .flex_wrap()
        .flex_shrink_0()
        .py_3()
        .border_b_1()
        .border_color(rgb(LINE))
        .child(
            div()
                .text_color(rgb(ACCENT))
                .child(format!("#{}", row.batch)),
        )
        .child(div().max_w(px(230.)).truncate().child(row.source.clone()))
        .child(row.started.clone())
        .when_some(row.resumed_from, |bar, id| {
            bar.child(format!("{} #{}", label("recovery36-from"), id))
        })
        .when(row.legacy, |bar| bar.child(caption("recovery36-legacy")))
        .when(row.stopped, |bar| {
            bar.child(caption("recovery36-stopped").text_color(rgb(WARNING)))
        })
        .children(stats.map(|(key, count)| div().child(format!("{} {}", label(key), count))))
        .when(row.held > 0, |bar| {
            bar.child(div().text_color(rgb(WARNING)).child(format!(
                "{} {}",
                label("review-id-held"),
                row.held
            )))
        })
        .when(row.reused > 0, |bar| {
            bar.child(format!("{} {}", label("import-reused"), row.reused))
        })
        .when_some(mismatch_notice(row.mismatched), |row, message| {
            row.child(div().text_color(rgb(WARNING)).child(message))
        })
}

/// Readable field names and grouped repeated values for side-by-side review.
pub(super) fn fields(work: &Bibliography) -> BTreeMap<String, String> {
    let mut values = BTreeMap::new();
    values.insert(
        label("type").into(),
        crate::i18n::kind_name(work.kind).into(),
    );
    values.insert(label("title").into(), work.title.clone());
    for (i, author) in work.authors.iter().enumerate() {
        let name = match author {
            Author::Person { family, given } => format!("{family}, {given}"),
            Author::Organization(group) => format!("{}  {group}", label("group")),
        };
        values.insert(format!("{} {}", label("author"), i + 1), name);
    }
    if let Some(year) = work.year {
        values.insert(label("year").into(), year.to_string());
    }
    for (name, value) in [
        (label("container"), &work.container_title),
        ("DOI", &work.doi),
        ("PMID", &work.pmid),
        (label("abstract"), &work.abstract_text),
    ] {
        if let Some(value) = value {
            values.insert(name.into(), value.clone());
        }
    }
    for (name, value, normalize) in [
        (
            "DOI",
            &work.doi,
            reference_application::identifiers::doi as fn(&str) -> String,
        ),
        ("PMID", &work.pmid, reference_application::identifiers::pmid),
    ] {
        if let Some(value) = value {
            if reference_domain::public_link::has_credentials(value) {
                values.insert(name.into(), label("review-id-private").into());
            } else {
                let key = normalize(value);
                if key != *value {
                    values.insert(format!("{} {name}", label("review-id-comparison")), key);
                }
            }
        }
    }
    for field in &work.metadata {
        let mut name = crate::i18n::field_name(&field.name).to_owned();
        if let Some(i) = field.author {
            name = format!("{name} ({} {})", label("author"), i + 1);
        }
        let entry = values.entry(name).or_default();
        if !entry.is_empty() {
            entry.push('\n');
        }
        entry.push_str(redact(&field.value));
    }
    values
}

fn redact(value: &str) -> &str {
    if reference_domain::public_link::has_credentials(value) {
        label("review-id-private")
    } else {
        value
    }
}

fn match_reason(row: &PreviewRow) -> Option<String> {
    let current = &row.existing.as_ref()?.bibliography;
    let incoming = &row.record.work;
    let mut matching = Vec::new();
    for (name, local, value, normalize) in [
        (
            "DOI",
            &current.doi,
            &incoming.doi,
            reference_application::identifiers::doi as fn(&str) -> String,
        ),
        (
            "PMID",
            &current.pmid,
            &incoming.pmid,
            reference_application::identifiers::pmid,
        ),
    ] {
        if let (Some(a), Some(b)) = (local, value)
            && !a.trim().is_empty()
            && normalize(a) == normalize(b)
        {
            matching.push(name);
        }
    }
    (!matching.is_empty())
        .then(|| format!("{}  {}", label("review-id-matching"), matching.join(" / ")))
}

fn comparison(row: &PreviewRow, proposed: Option<&Bibliography>) -> Div {
    let incoming = fields(proposed.unwrap_or(&row.record.work));
    let mut current = row
        .existing
        .as_ref()
        .map(|r| fields(&r.bibliography))
        .unwrap_or_default();
    let mut lines = Vec::new();
    for (name, value) in incoming {
        let old = current.remove(&name);
        let changed = row.existing.is_some() && old.as_ref() != Some(&value);
        lines.push((name, old, value, changed));
    }
    lines.extend(
        current
            .into_iter()
            .map(|(key, old)| (key, Some(old), String::new(), true)),
    );
    lines.sort_by_key(|line| !line.3);
    v_flex()
        .gap_2()
        .flex_shrink_0()
        .children(lines.into_iter().map(|(key, old, value, changed)| {
            let mut field = v_flex()
                .gap_1()
                .py_1()
                .border_b_1()
                .border_color(rgb(LINE))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(if changed { WARNING } else { MUTED }))
                        .child(key),
                );
            if changed {
                field = field.child(div().text_color(rgb(MUTED)).child(format!(
                    "{}  {}",
                    label("import-before"),
                    old.as_deref().unwrap_or("-")
                )));
            }
            let text = if changed {
                format!(
                    "{}  {}",
                    if proposed.is_some() {
                        reconcile::text("compare")
                    } else {
                        label("import-after")
                    },
                    if value.is_empty() { "-" } else { &value }
                )
            } else {
                value
            };
            field.child(text)
        }))
}

impl ImportView {
    fn composing(&self, cx: &gpui::App) -> bool {
        [&self.file, &self.source, &self.root]
            .iter()
            .any(|state| state.read(cx).is_composing())
    }

    fn lookup_settings(&self, cx: &Context<Self>) -> Div {
        let input = self.identifier.read(cx);
        let query = Lookup::parse(&input.value());
        let busy = self.busy || input.is_composing();
        v_flex()
            .gap_3()
            .child(caption("lookup-guide"))
            .child(
                Input::new(&self.identifier)
                    .aria_label(label("lookup-hint"))
                    .disabled(self.busy),
            )
            .when_some(query.as_ref(), |panel, request| {
                panel
                    .child(
                        h_flex()
                            .gap_3()
                            .child(caption("lookup-host").w(px(90.)))
                            .child(format!("{}  ({})", request.source(), request.host())),
                    )
                    .child(
                        h_flex()
                            .gap_3()
                            .child(caption("lookup-value").w(px(90.)))
                            .child(div().flex_1().min_w_0().child(request.value().to_owned())),
                    )
            })
            .when(query.is_none() && !input.value().is_empty(), |panel| {
                panel.child(caption("lookup-bad-id").text_color(rgb(WARNING)))
            })
            .child(caption("lookup-privacy"))
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        button("lookup-fetch")
                            .primary()
                            .disabled(busy || query.is_none())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                // Never send a value that changed after the last rendered confirmation.
                                let input = this.identifier.read(cx);
                                if let Some(reviewed) = &query
                                    && this.lookup_mode
                                    && !input.is_composing()
                                    && Lookup::parse(&input.value()).as_ref() == Some(reviewed)
                                {
                                    this.start(Request::Lookup(reviewed.clone()), cx);
                                }
                            })),
                    )
                    .child(
                        button("lookup-back")
                            .outline()
                            .disabled(self.busy)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.lookup_mode = false;
                                this.message = "";
                                cx.notify();
                            })),
                    )
                    .when(self.busy, |bar| bar.child(caption("lookup-busy"))),
            )
            .when(!self.message.is_empty(), |panel| {
                panel.child(
                    div()
                        .text_color(rgb(if self.message == "import-done" {
                            ACCENT
                        } else {
                            WARNING
                        }))
                        .child(label(self.message)),
                )
            })
    }

    fn settings(&self, cx: &Context<Self>) -> Div {
        let field = |key, input: &Entity<InputState>| {
            h_flex().gap_3().child(caption(key).w(px(145.))).child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Input::new(input).aria_label(label(key)).disabled(self.busy)),
            )
        };
        v_flex()
            .gap_3()
            .flex_1()
            .min_h_0()
            .child(caption("import-guide"))
            .child(self.profiles.render(self.busy || self.composing(cx), cx))
            .child(
                field("import-file", &self.file).child(
                    button("import-browse")
                        .outline()
                        .disabled(self.busy)
                        .on_click(
                            cx.listener(|this, _, window, cx| this.browse(false, window, cx)),
                        ),
                ),
            )
            .child(
                h_flex()
                    .gap_3()
                    .child(caption("import-format").w(px(145.)))
                    .children(FORMATS.map(|(name, format)| {
                        button(name)
                            .map(|b| {
                                if format == self.format {
                                    b.primary()
                                } else {
                                    b.outline()
                                }
                            })
                            .disabled(self.busy)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.format = format;
                                cx.notify();
                            }))
                    }))
                    .child(caption("UTF-8")),
            )
            .child(field("import-source", &self.source))
            .child(caption("import-source-help").ml(px(157.)))
            .child(
                field("import-root", &self.root).child(
                    button("import-directory")
                        .outline()
                        .disabled(self.busy)
                        .on_click(cx.listener(|this, _, window, cx| this.browse(true, window, cx))),
                ),
            )
            .when(self.needs_root_review(cx), |panel| {
                let local = config::absolute(Path::new(self.root.read(cx).value().trim()));
                panel.child(
                    h_flex()
                        .gap_2()
                        .ml(px(157.))
                        .child(
                            caption(if local {
                                "profile-root-review"
                            } else {
                                "profile-root-foreign"
                            })
                            .text_color(rgb(WARNING)),
                        )
                        .child(
                            button("profile-root-confirm")
                                .outline()
                                .disabled(self.busy || !local)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if config::absolute(Path::new(
                                        this.root.read(cx).value().trim(),
                                    )) {
                                        this.review_root = false;
                                        cx.notify();
                                    }
                                })),
                        )
                        .child(
                            button("profile-root-skip")
                                .outline()
                                .disabled(self.busy)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.root
                                        .update(cx, |state, cx| state.set_value("", window, cx));
                                    this.review_root = false;
                                    cx.notify();
                                })),
                        ),
                )
            })
            .child(
                h_flex()
                    .gap_3()
                    .py_2()
                    .child(
                        Button::new("import-preview")
                            .primary()
                            .label(label("import-preview"))
                            .disabled(self.busy || self.needs_root_review(cx))
                            .on_click(cx.listener(|this, _, _, cx| this.preview(None, cx))),
                    )
                    .child(
                        button("import-history")
                            .outline()
                            .disabled(self.busy)
                            .on_click(
                                cx.listener(|this, _, _, cx| this.start(Request::History, cx)),
                            ),
                    )
                    .child(
                        button("lookup-open")
                            .outline()
                            .disabled(self.busy)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.lookup_mode = true;
                                this.message = "";
                                this.identifier
                                    .update(cx, |input, cx| input.focus(window, cx));
                                cx.notify();
                            })),
                    )
                    .child(div().flex_1())
                    .child(
                        button("import-close")
                            .ghost()
                            .on_click(cx.listener(|_, _, window, _| window.remove_window())),
                    ),
            )
            .when(self.busy, |panel| panel.child(caption("import-reading")))
            .when(!self.message.is_empty(), |panel| {
                panel.child(
                    div()
                        .text_color(rgb(if self.message == "import-done" {
                            ACCENT
                        } else {
                            WARNING
                        }))
                        .child(label(self.message))
                        .when(self.message == "import-pdf-changed", |alert| {
                            alert.when_some(self.changed_pdf.clone(), |alert, file| {
                                alert.child(div().truncate().child(file))
                            })
                        }),
                )
            })
            .when(!self.history.is_empty(), |panel| {
                let resumed = self
                    .history
                    .iter()
                    .filter_map(|item| item.resumed_from)
                    .collect::<std::collections::HashSet<_>>();
                panel.child(
                    v_flex()
                        .id("import-history-list")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .child(caption("recovery36-help"))
                        .children(self.history.iter().map(|item| {
                            let batch = item.batch;
                            let continued = resumed.contains(&batch);
                            summary(item).when(
                                !continued && (item.pending > 0 || item.missing > 0),
                                |bar| {
                                    bar.child(
                                        Button::new(("resume-import", batch as u64))
                                            .outline()
                                            .small()
                                            .label(label("recovery36-resume"))
                                            .disabled(self.busy || self.needs_root_review(cx))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.preview(Some(batch), cx)
                                            })),
                                    )
                                },
                            )
                        })),
                )
            })
    }

    fn row(&self, index: usize, row: &PreviewRow, cx: &Context<Self>) -> impl IntoElement + use<> {
        let action = self.actions.get(index).copied().unwrap_or(Action::Skip);
        let review =
            row.missing > 0 || !row.record.warnings.is_empty() || row.identifier_conflict();
        h_flex()
            .id(("import-row", index))
            .h(px(42.))
            .px_2()
            .gap_2()
            .w_full()
            .cursor_pointer()
            .border_b_1()
            .border_color(rgb(LINE))
            .hover(|s| s.bg(rgb(crate::ui::theme::HOVER)))
            .when(self.selected == index, |s| {
                s.bg(rgb(crate::ui::theme::TINT))
            })
            .child(
                div()
                    .text_color(rgb(if review { WARNING } else { MUTED }))
                    .w(px(92.))
                    .child(format!(
                        "{}{}",
                        if review { "! " } else { "" },
                        status_text(row.status)
                    )),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .child(row.record.work.title.clone()),
            )
            .child(
                div()
                    .text_color(rgb(if action == Action::Skip {
                        MUTED
                    } else {
                        ACCENT
                    }))
                    .child(action_text(action)),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.selected = index;
                this.message = "";
                this.confirm = false;
                cx.notify();
            }))
    }

    fn details(&self, row: &PreviewRow, cx: &Context<Self>) -> Div {
        let item = &row.record;
        let selected = self.selected;
        let retry_pdf = self.plan.as_ref().is_some_and(|p| p.pdf_retry(selected));
        let projected = self
            .fields
            .get(&selected)
            .map(|selection| row.reconciled(selection));
        let options = choices(row.status)
            .iter()
            .copied()
            .enumerate()
            .map(|(index, action)| {
                let active = self.actions.get(selected) == Some(&action);
                Button::new(("import-choice", index))
                    .small()
                    .label(action_text(action))
                    .map(|b| if active { b.primary() } else { b.outline() })
                    .disabled(self.busy)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(choice) = this.actions.get_mut(selected) {
                            *choice = action;
                            if action == Action::Skip
                                && let Some(plan) = &mut this.plan
                            {
                                Arc::make_mut(plan).clear_row_approvals(selected);
                            }
                            this.fields.remove(&selected);
                        }
                        this.confirm = false;
                        cx.notify();
                    }))
            });
        let mut details = v_flex()
            .gap_2()
            .flex_shrink_0()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(item.work.title.clone()),
            )
            .child(format!(
                "{}  {}     {}  {}",
                label("key"),
                if self.actions.get(selected) == Some(&Action::Reconcile) {
                    row.existing
                        .as_ref()
                        .map(|r| r.citation_key.as_str())
                        .unwrap_or(&row.key)
                } else {
                    &row.key
                },
                label("import-record"),
                redact(item.source_id.as_deref().unwrap_or("-"))
            ))
            .when_some(match_reason(row), |panel, message| {
                panel.child(div().text_color(rgb(MUTED)).child(message))
            })
            .when(row.identifier_conflict(), |panel| {
                panel.child(
                    div()
                        .text_color(rgb(WARNING))
                        .child(label("review-id-conflict")),
                )
            })
            .child(caption("import-links").child(format!(
                " {}     {} {}",
                item.attachments.len(),
                label("import-missing"),
                row.missing
            )))
            .children(item.attachments.iter().enumerate().map(|(slot, path)| {
                let verify = self
                    .plan
                    .as_ref()
                    .is_some_and(|p| p.recheck_copy(selected, slot));
                let ask = self
                    .plan
                    .as_ref()
                    .is_some_and(|p| p.requires_approval(selected, slot));
                let approved = self
                    .plan
                    .as_ref()
                    .is_some_and(|p| p.attachment_approved(selected, slot));
                v_flex()
                    .gap_1()
                    .text_color(rgb(MUTED))
                    .child(redact(path).to_owned())
                    .when(verify, |item| item.child(caption("import-verify-copy")))
                    .when(ask, |item| {
                        item.child(
                            h_flex()
                                .gap_2()
                                .child(
                                    gpui_kit::component::checkbox::Checkbox::new((
                                        "approve-pdf",
                                        slot,
                                    ))
                                    .accessibility_label(format!(
                                        "{} {}",
                                        label("review-id-attach"),
                                        redact(path)
                                    ))
                                    .disabled(
                                        self.busy
                                            || self.actions.get(selected) != Some(&Action::Keep),
                                    )
                                    .checked(approved)
                                    .on_change(cx.listener(move |this, checked: &bool, _, cx| {
                                        if this.busy
                                            || this.selected != selected
                                            || this.actions.get(selected) != Some(&Action::Keep)
                                        {
                                            return;
                                        }
                                        if let Some(plan) = &mut this.plan
                                            && Arc::make_mut(plan)
                                                .approve_attachment(selected, slot, *checked)
                                                .is_err()
                                        {
                                            this.message = "import-stale";
                                        }
                                        this.confirm = false;
                                        cx.notify();
                                    })),
                                )
                                .child(
                                    div()
                                        .text_color(rgb(if approved { ACCENT } else { WARNING }))
                                        .child(label(if approved {
                                            "review-id-approved"
                                        } else {
                                            "review-id-attach"
                                        })),
                                ),
                        )
                    })
            }))
            .children(item.warnings.iter().map(|msg| {
                div()
                    .text_color(rgb(WARNING))
                    .child(warning(msg).to_owned())
            }));
        if let Some(key) = row.merged_from() {
            details = details.child(div().text_color(rgb(WARNING)).child(format!(
                "{} {}  {}",
                label("import-merged-from"),
                key,
                label("import-merged-review")
            )));
        }
        if let Some(existing) = &row.existing {
            let id = existing.id;
            let previous = self.previous.as_ref().filter(|(key, _)| *key == id);
            details = details
                .child(caption("import-current").child(format!(
                    "   {}   {}",
                    existing.citation_key.as_str(),
                    existing.bibliography.title
                )))
                .child(
                    h_flex().gap_2().child(
                        button(if previous.is_some() {
                            "import-hide-original"
                        } else {
                            "import-original"
                        })
                        .outline()
                        .disabled(self.busy)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.previous.as_ref().is_some_and(|(key, _)| *key == id) {
                                this.previous = None;
                                cx.notify();
                            } else {
                                this.start(Request::Original(id), cx);
                            }
                        })),
                    ),
                )
                .when(!self.message.is_empty(), |panel| {
                    panel.child(caption(self.message))
                })
                .when_some(previous, |panel, (_, text)| {
                    panel.child(
                        div()
                            .text_size(px(13.))
                            .text_color(rgb(MUTED))
                            .child(redact(text).to_owned()),
                    )
                });
        }
        v_flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .gap_2()
            .pl_4()
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .flex_shrink_0()
                    .child(caption("import-action"))
                    .children(options),
            )
            .child(
                v_flex()
                    .id(("import-details", selected))
                    .overflow_y_scroll()
                    .flex_1()
                    .min_h_0()
                    .gap_2()
                    .pr_3()
                    .child(details)
                    .when(retry_pdf, |panel| panel.child(caption("recovery36-pdf")))
                    .when(!retry_pdf, |panel| panel.children(self.reconciler(row, cx)))
                    .child(match projected.as_ref() {
                        Some(Ok(work)) => comparison(row, Some(work)),
                        Some(Err(_)) => div().text_color(rgb(WARNING)).child(label("import-stale")),
                        None => comparison(row, None),
                    })
                    .child(caption("import-raw").flex_shrink_0())
                    .child(
                        div()
                            .text_size(px(13.))
                            .flex_shrink_0()
                            .child(redact(&item.raw).to_owned()),
                    ),
            )
    }

    fn review(&self, plan: &Preview, cx: &Context<Self>) -> Div {
        let list = uniform_list(
            "import-rows",
            plan.rows.len(),
            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                range
                    .filter_map(|i| {
                        this.plan
                            .as_ref()?
                            .rows
                            .get(i)
                            .map(|row| this.row(i, row, cx))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .w_full()
        .flex_1()
        .min_h_0();
        let selected = self.actions.iter().filter(|a| **a != Action::Skip).count();
        let conflict = plan.conflicting_targets(&self.actions);
        let updates = self
            .actions
            .iter()
            .filter(|a| matches!(a, Action::Update | Action::Reconcile))
            .count();
        let file = self.file.read(cx).value();
        let summary = if self.lookup_mode {
            Lookup::parse(&self.identifier.read(cx).value())
                .map(|query| {
                    format!(
                        "{}   {}   {}   {}   UTF-8",
                        query.source(),
                        query.host(),
                        query.value(),
                        format_name(query.format())
                    )
                })
                .unwrap_or_default()
        } else {
            let source = source_id(Path::new(file.trim()), &self.source.read(cx).value());
            format!(
                "{}   {} {}   {}   {}   UTF-8",
                format_name(self.format),
                plan.rows.len(),
                label("count"),
                source,
                file
            )
        };
        let summary = match plan.resumed_from() {
            Some(batch) => format!("{} #{}   {}", label("recovery36-from"), batch, summary),
            None => summary,
        };
        let mut controls = h_flex()
            .gap_3()
            .flex_shrink_0()
            .pt_2()
            .border_t_1()
            .border_color(rgb(LINE));
        if let Some(cancel) = self.applying.clone() {
            controls = controls
                .child(format!(
                    "{}  {} / {}",
                    label("import-progress"),
                    self.progress,
                    plan.rows.len()
                ))
                .child(div().flex_1())
                .child(
                    button("import-stop")
                        .outline()
                        .disabled(cancel.load(Ordering::Relaxed))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cancel.store(true, Ordering::Relaxed);
                            cx.notify();
                        })),
                );
        } else {
            controls = controls
                .child(
                    button("import-back")
                        .disabled(self.busy)
                        .ghost()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.reset();
                            cx.notify();
                        })),
                )
                .child(div().flex_1())
                .child(format!(
                    "{}{}    {} {}",
                    selected,
                    label("selected"),
                    label("import-updated"),
                    updates
                ))
                .child(
                    Button::new("import-apply")
                        .primary()
                        .label(if self.confirm && !self.fields.is_empty() {
                            reconcile::text("confirm")
                        } else if self.confirm {
                            label("import-confirm")
                        } else {
                            label("import-apply")
                        })
                        .disabled(self.busy || selected == 0 || conflict.is_some())
                        .on_click(cx.listener(|this, _, _, cx| this.apply(cx))),
                )
                .child(
                    button("cancel")
                        .outline()
                        .on_click(cx.listener(|_, _, window, _| window.remove_window())),
                );
        }
        v_flex()
            .flex_1()
            .min_h_0()
            .gap_3()
            .child(div().text_color(rgb(MUTED)).truncate().child(summary))
            .child(self.counts.summary())
            .when(self.counts.conflicts > 0, |panel| {
                panel.child(div().text_color(rgb(WARNING)).child(format!(
                    "{} {}",
                    label("review-id-review-count"),
                    self.counts.conflicts
                )))
            })
            .child(
                h_flex()
                    .items_stretch()
                    .min_h_0()
                    .flex_1()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .border_1()
                            .border_color(rgb(LINE))
                            .rounded_lg()
                            .overflow_hidden()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .p_2()
                                    .flex_shrink_0()
                                    .child(
                                        button("import-defaults")
                                            .outline()
                                            .disabled(self.busy)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                if let Some(plan) = &mut this.plan {
                                                    Arc::make_mut(plan).clear_approvals();
                                                    this.fields.clear();
                                                    this.actions = plan
                                                        .rows
                                                        .iter()
                                                        .map(|r| choices(r.status)[0])
                                                        .collect();
                                                }
                                                this.confirm = false;
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        button("import-clear")
                                            .ghost()
                                            .disabled(self.busy)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.actions.fill(Action::Skip);
                                                if let Some(plan) = &mut this.plan {
                                                    Arc::make_mut(plan).clear_approvals();
                                                }
                                                this.fields.clear();
                                                this.confirm = false;
                                                cx.notify();
                                            })),
                                    ),
                            )
                            .child(list),
                    )
                    .when_some(plan.rows.get(self.selected), |panel, row| {
                        panel.child(self.details(row, cx))
                    }),
            )
            .when_some(conflict, |panel, index| {
                panel.child(div().text_color(rgb(WARNING)).child(format!(
                    "{} {}",
                    index + 1,
                    reconcile::text("conflict")
                )))
            })
            .when(self.confirm && !self.fields.is_empty(), |panel| {
                panel.child(
                    div()
                        .text_color(rgb(WARNING))
                        .child(reconcile::text("warning")),
                )
            })
            .when(
                self.confirm && self.actions.contains(&Action::Update),
                |panel| {
                    panel.child(
                        div()
                            .text_color(rgb(WARNING))
                            .child(label("import-overwrite-warning")),
                    )
                },
            )
            .child(controls)
    }
}

impl Render for ImportView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .gap_3()
            .p_5()
            .bg(rgb(0xffffff))
            .text_color(rgb(0x1c303f))
            .text_size(px(14.))
            .child(
                div()
                    .text_size(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(label(if self.plan.is_some() {
                        "import-preview"
                    } else if self.lookup_mode {
                        "lookup-open"
                    } else {
                        "import-title"
                    })),
            )
            .child(match &self.plan {
                Some(plan) => self.review(plan, cx),
                None if self.lookup_mode => self.lookup_settings(cx),
                None => self.settings(cx),
            })
    }
}

fn warning(message: &str) -> &str {
    match message {
        "Missing title" => label("invalid-title"),
        "Unmapped fields retained" => label("import-unmapped"),
        "Check publication date" => label("import-check-date"),
        "Conflicting PMIDs" => label("import-check-pmid"),
        "Conflicting DOIs" => label("import-check-doi"),
        "Check source type" => label("import-check-type"),
        "Check TeX commands" => label("import-check-tex"),
        "Verify customized EndNote fields" => label("import-custom"),
        "Unassigned author detail" => label("import-author-detail"),
        "Missing RIS end marker" => label("import-check-end"),
        _ => message,
    }
}

#[derive(Clone, Default, Debug, Eq, PartialEq)]
struct Counts {
    new: usize,
    existing: usize,
    review: usize,
    invalid: usize,
    missing: usize,
    conflicts: usize,
}

impl Counts {
    fn from_rows(rows: impl Iterator<Item = (Status, usize)>) -> Self {
        let mut result = Self::default();
        for (status, missing) in rows {
            match status {
                Status::New => result.new += 1,
                Status::Existing => result.existing += 1,
                Status::Invalid => result.invalid += 1,
                Status::Changed
                | Status::Ambiguous
                | Status::KeyConflict
                | Status::Trashed
                | Status::Merged => result.review += 1,
            }
            result.missing += missing;
        }
        result
    }

    fn summary(&self) -> Div {
        let numbers = [
            ("import-new", self.new),
            ("import-existing", self.existing),
            ("import-review", self.review),
            ("import-invalid", self.invalid),
            ("import-missing", self.missing),
        ];
        h_flex()
            .gap_4()
            .flex_shrink_0()
            .children(numbers.map(|(key, count)| {
                let warning = count > 0
                    && matches!(key, "import-invalid" | "import-missing" | "import-review");
                div()
                    .text_color(rgb(if warning { WARNING } else { MUTED }))
                    .child(format!("{}  {}", label(key), count))
            }))
    }
}
fn completion_label(pending: usize, stopped: bool) -> &'static str {
    if stopped && pending > 0 {
        "import-stopped"
    } else {
        "import-done"
    }
}

fn show_notice(title: &str, elapsed: Duration, enabled: bool, threshold: u64) -> bool {
    title != "import-done" || (enabled && elapsed >= Duration::from_secs(threshold))
}

fn import_notice(
    summary: &Summary,
    stopped: bool,
    elapsed: Duration,
    enabled: bool,
    threshold: u64,
) -> Option<(&'static str, String)> {
    let title = if stopped && (summary.pending > 0 || summary.missing > 0) {
        "import-stopped"
    } else if summary.failed + summary.review + summary.missing > 0 {
        "import-issues"
    } else {
        "import-done"
    };
    if !show_notice(title, elapsed, enabled, threshold) {
        return None;
    }
    let counts = [
        ("import-total", summary.total),
        ("import-new", summary.added),
        ("import-updated", summary.updated),
        ("import-review", summary.review),
        ("import-failed", summary.failed),
        ("import-missing", summary.missing),
        ("review-id-held", summary.held),
        ("recovery36-skipped", summary.skipped),
        ("import-pending", summary.pending),
    ]
    .into_iter()
    .filter(|(_, n)| *n != 0)
    .map(|(key, n)| format!("{} {n}", label(key)))
    .chain(mismatch_notice(summary.mismatched))
    .collect::<Vec<_>>()
    .join("   ");
    Some((title, counts))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conflicting_and_deleted_records_never_default_to_writes() {
        assert_eq!(choices(Status::New), [Action::Insert, Action::Skip]);
        assert_eq!(choices(Status::Existing), [Action::Keep, Action::Skip]);
        assert_eq!(
            choices(Status::Changed),
            [Action::Skip, Action::Keep, Action::Update]
        );
        for status in [Status::Ambiguous, Status::KeyConflict, Status::Merged] {
            assert_eq!(choices(status), [Action::Skip, Action::Separate]);
        }
        for status in [Status::Trashed, Status::Invalid] {
            assert_eq!(choices(status), [Action::Skip]);
        }
    }

    #[test]
    fn preview_only_does_not_write_and_overwrites_need_confirmation() {
        assert!(!may_apply(&[], true));
        assert!(!may_apply(&[Action::Skip], true));
        assert!(may_apply(&[Action::Skip, Action::Insert], false));
        assert!(!may_apply(&[Action::Keep, Action::Update], false));
        assert!(may_apply(&[Action::Keep, Action::Update], true));
        assert!(!may_apply(&[Action::Reconcile], false));
        assert!(may_apply(&[Action::Reconcile], true));
    }

    #[test]
    fn user_supplied_library_name_survives_a_file_rename() {
        assert_eq!(source_id(Path::new("folder/input.bib"), "  "), "input");
        assert_eq!(
            source_id(Path::new("folder/other.bib"), " old name "),
            "old name"
        );
    }

    #[test]
    fn preview_counts_every_record_once_and_missing_links_independently() {
        let rows = [
            (Status::New, 3),
            (Status::Existing, 0),
            (Status::Invalid, 1),
            (Status::Changed, 1),
            (Status::Ambiguous, 0),
            (Status::KeyConflict, 0),
            (Status::Trashed, 0),
        ];
        assert_eq!(
            Counts::from_rows(rows.into_iter()),
            Counts {
                new: 1,
                existing: 1,
                invalid: 1,
                review: 4,
                missing: 5,
                conflicts: 0
            }
        );
    }

    #[test]
    fn held_pdfs_and_normalized_identifiers_are_visible_without_secrets()
    -> Result<(), Box<dyn std::error::Error>> {
        let issues = Summary {
            held: 1,
            missing: 2,
            ..Default::default()
        };
        let notice =
            import_notice(&issues, false, Duration::ZERO, false, 2).ok_or("missing notice")?;
        assert_eq!(notice.0, "import-issues");
        assert!(notice.1.contains(&format!("{} 1", label("review-id-held"))));
        let xml = "<record><title>Study</title><pmid>PMID: \u{ff10}123</pmid><doi>https://doi.org/10.1000/A?source=journal</doi></record>";
        let mut work = reference_import::parse(Format::EndNoteXml, xml.as_bytes())?
            .remove(0)
            .work;
        let values = fields(&work);
        assert!(values.values().any(|value| value.contains("10.1000/a")));
        assert!(values.values().any(|value| value.contains("0123")));
        work.doi = Some("https://doi.org/10.1000/a?token=SECRET".into());
        assert!(
            fields(&work)
                .values()
                .all(|value| !value.contains("SECRET"))
        );
        Ok(())
    }

    #[test]
    fn deliberately_skipped_rows_are_not_a_cancellation() {
        assert_eq!(completion_label(1, false), "import-done");
        assert_eq!(completion_label(1, true), "import-stopped");
        assert_eq!(completion_label(0, true), "import-done");
    }

    #[test]
    fn configured_notifications_only_filter_successes() {
        let slow = Duration::from_secs(6);
        assert!(!show_notice("import-done", slow, false, 0));
        assert!(!show_notice("import-done", slow, true, 7));
        assert!(show_notice("import-done", slow, true, 6));
        assert!(show_notice("import-done", Duration::ZERO, true, 0));
        for title in ["import-incomplete", "import-issues", "import-stopped"] {
            assert!(show_notice(title, Duration::ZERO, false, 10));
        }
    }

    #[test]
    fn import_notifications_distinguish_fast_slow_and_incomplete_batches() {
        use std::time::Duration;
        let complete = Summary {
            added: 2,
            updated: 3,
            total: 5,
            matched: 3,
            ..Default::default()
        };
        let fast = Duration::from_millis(1999);
        assert!(import_notice(&complete, false, fast, true, 2).is_none());
        let notice = import_notice(&complete, false, Duration::from_secs(2), true, 2);
        assert!(notice.is_some_and(|(title, message)| title == "import-done"
            && message.contains(&format!("{} 2", label("import-new")))
            && message.contains(&format!("{} 3", label("import-updated")))));
        let partial = Summary {
            pending: 1,
            ..Default::default()
        };
        assert!(
            import_notice(&partial, true, fast, false, 2)
                .is_some_and(|(title, _)| title == "import-stopped")
        );
        let interrupted_pdf = Summary {
            missing: 1,
            ..Default::default()
        };
        assert!(
            import_notice(&interrupted_pdf, true, fast, false, 2)
                .is_some_and(|(title, _)| title == "import-stopped")
        );
        let issues = Summary {
            failed: 1,
            ..Default::default()
        };
        assert!(
            import_notice(&issues, false, fast, false, 2)
                .is_some_and(|(title, message)| title == "import-issues"
                    && message.contains(&format!("{} 1", label("import-failed"))))
        );
    }

    #[test]
    fn hash_mismatch_notice_identifies_the_subset_of_missing_files_and_the_next_step() {
        let mut issues = Summary {
            missing: 3,
            mismatched: 2,
            ..Default::default()
        };
        let notice = |s: &Summary| import_notice(s, false, Duration::ZERO, false, 2);
        assert!(notice(&issues).is_some_and(|(key, message)| {
            key == "import-issues"
                && message.contains(&format!("{} 3", label("import-missing")))
                && message.contains(&format!("{} 2", label("import-mismatch")))
                && message.contains(label("import-mismatch-action"))
        }));
        issues.mismatched = 0;
        assert!(
            notice(&issues).is_some_and(|(_, message)| !message.contains(label("import-mismatch")))
        );
    }

    #[test]
    fn history_retry_previews_only_pending_rows_and_reports_wrong_input()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("library.sqlite3");
        drop(reference_storage::SqliteStore::open(&db)?);
        let file = dir.path().join("records.ris");
        let raw = "TY  - JOUR\nID  - A\nTI  - One\nER  -\nTY  - JOUR\nID  - B\nTI  - Two\nER  -\n";
        std::fs::write(&file, raw)?;
        let source = "test";
        let plan = transfer::preview(&db, &file, Format::Ris, source, None)?;
        let flag = AtomicBool::new(false);
        let prior = transfer::apply(&db, &plan, &[Action::Skip, Action::Insert], &flag, |_| {
            flag.store(true, Ordering::Relaxed)
        })?;
        let request = || {
            Request::Preview {
                file: file.clone(),
                source: source.into(),
                format: Format::Ris,
                root: None,
                resume: Some(prior.batch),
            }
            .run(&db, &AtomicBool::new(false), async_channel::bounded(1).0)
        };
        let Reply::Preview(retry) = request()? else {
            return Err("preview missing".into());
        };
        assert_eq!(retry.rows.len(), 1);
        assert_eq!(retry.rows[0].record.work.title, "Two");
        assert_eq!(retry.resumed_from(), Some(prior.batch));
        std::fs::write(&file, raw.replace("One", "Different"))?;
        assert!(matches!(request(), Err("recovery36-source-mismatch")));
        Ok(())
    }

    #[test]
    fn import_worker_names_changed_pdf_and_stops_on_destination_replacement()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let db = root.join("library.sqlite3");
        let file = root.join("study.ris");
        let pdf = root.join("article.pdf");
        drop(reference_storage::SqliteStore::open(&db)?);
        std::fs::write(&file, "TY  - JOUR\nTI  - Study\nL1  - article.pdf\nER  -\n")?;
        std::fs::write(&pdf, b"%PDF-1.7 A")?;
        let plan = Arc::new(transfer::preview(
            &db,
            &file,
            Format::Ris,
            "study",
            Some(root),
        )?);
        let apply = || {
            Request::Apply(plan.clone(), vec![Action::Insert], Selections::new()).run(
                &db,
                &AtomicBool::new(false),
                async_channel::bounded(1).0,
            )
        };
        std::fs::write(&pdf, b"%PDF-1.7 B")?;
        assert!(matches!(apply(), Ok(Reply::AttachmentChanged(name)) if name == "#1  article.pdf"));
        std::fs::rename(&db, root.join("old"))?;
        drop(reference_storage::SqliteStore::open(&db)?);
        assert!(matches!(apply(), Err("import-target-changed")));
        assert!(transfer::history(&db)?.is_empty());
        Ok(())
    }

    #[test]
    fn worker_preview_is_read_only_and_matching_row_can_show_its_saved_original()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("test.sqlite3");
        drop(reference_storage::SqliteStore::open(&db)?);
        let file = dir.path().join("records.bib");
        let raw = "@article{Study,title={Original},year={2020}}";
        std::fs::write(&file, raw)?;
        let read = || Request::Preview {
            file: file.clone(),
            format: Format::BibTex,
            source: "lab".into(),
            root: None,
            resume: None,
        };
        let run = |request: Request| {
            request.run(&db, &AtomicBool::new(false), async_channel::bounded(1).0)
        };
        let Reply::Preview(plan) = run(read())? else {
            return Err("preview missing".into());
        };
        assert_eq!(plan.rows[0].status, Status::New);
        let Reply::History(batches) = run(Request::History)? else {
            return Err("history missing".into());
        };
        assert!(batches.is_empty());
        let Reply::Completed(summary) = run(Request::Apply(
            plan,
            vec![Action::Insert],
            Selections::new(),
        ))?
        else {
            return Err("apply failed".into());
        };
        assert_eq!(summary.added, 1);
        let Reply::Preview(again) = run(read())? else {
            return Err("repeat preview missing".into());
        };
        let id = again.rows[0].existing.as_ref().ok_or("missing match")?.id;
        let Reply::Original(saved_id, text) = run(Request::Original(id))? else {
            return Err("missing original".into());
        };
        assert_eq!(saved_id, id);
        assert_eq!(text.as_deref(), Some(raw));
        std::fs::write(&file, "@article{Study,title={Changed},year={2021}}")?;
        assert!(matches!(
            run(Request::Apply(again, vec![Action::Keep], Selections::new())),
            Err("import-stale")
        ));
        Ok(())
    }
}
