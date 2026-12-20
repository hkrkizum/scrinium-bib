//! Interactive reference registration and search.

mod form;
mod view;
mod worker;

use std::{collections::HashMap, path::PathBuf, sync::LazyLock};

use gpui::{
    App, Bounds, Context, Entity, Window, WindowBounds, WindowOptions, prelude::*, px, rgb, size,
};
use gpui_kit::component::{
    Theme, ThemeMode,
    input::{InputEvent, InputState},
};
use reference_application::{SearchResults, SearchSort};
use reference_domain::{ReferenceId, ReferenceKind};

use crate::form::{Draft, FormError};
use crate::worker::{Command, Event, Failure, Query, Worker};

fn label(key: &'static str) -> &'static str {
    static TEXT: LazyLock<HashMap<&str, &str>> = LazyLock::new(|| {
        include_str!("ja.tsv")
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .collect()
    });
    TEXT.get(key).copied().unwrap_or(key)
}

fn field(hint: &'static str, window: &mut Window, cx: &mut App) -> Entity<InputState> {
    cx.new(|cx| InputState::new(window, cx).placeholder(label(hint)))
}

struct Editor {
    kind: ReferenceKind,
    organization: bool,
    title: Entity<InputState>,
    key: Entity<InputState>,
    year: Entity<InputState>,
    family: Entity<InputState>,
    given: Entity<InputState>,
    group: Entity<InputState>,
    container: Entity<InputState>,
    doi: Entity<InputState>,
    message: Option<&'static str>,
    saving: bool,
}

impl Editor {
    fn new(window: &mut Window, cx: &mut App) -> Self {
        Self {
            kind: ReferenceKind::JournalArticle,
            organization: false,
            title: field("title-hint", window, cx),
            key: field("key-hint", window, cx),
            year: field("2024", window, cx),
            family: field("family", window, cx),
            given: field("given", window, cx),
            group: field("organization", window, cx),
            container: field("", window, cx),
            doi: field("10.1234/example", window, cx),
            message: None,
            saving: false,
        }
    }

    fn draft(&self, cx: &App) -> Draft {
        let value = |field: &Entity<InputState>| field.read(cx).value().to_string();
        Draft {
            kind: Some(self.kind),
            title: value(&self.title),
            key: value(&self.key),
            year: value(&self.year),
            organization: self.organization,
            family: value(if self.organization {
                &self.group
            } else {
                &self.family
            }),
            given: value(&self.given),
            container_title: value(&self.container),
            doi: value(&self.doi),
        }
    }
}

struct LibraryView {
    worker: Option<Worker>,
    editor: Editor,
    search: Entity<InputState>,
    query: Query,
    results: SearchResults,
    selected: Option<ReferenceId>,
    search_failed: bool,
    unavailable: bool,
}

impl LibraryView {
    fn new(
        worker: Worker,
        events: async_channel::Receiver<Event>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = field("search-title", window, cx);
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
        cx.spawn_in(window, async move |view, cx| {
            loop {
                let event = events.recv().await.unwrap_or(Event::OpenFailed);
                let disconnected = matches!(event, Event::OpenFailed);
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
        window.on_window_should_close(cx, move |_, cx| !closing.read(cx).editor.saving);
        let library_id = window.window_handle().window_id();
        cx.on_window_closed(move |cx, id| {
            if id != library_id {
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
            worker: Some(worker),
            editor: Editor::new(window, cx),
            search,
            query: Query {
                key_mode: false,
                term: String::new(),
                sort: SearchSort::Registration,
                offset: 0,
                limit: 50,
                generation: 0,
            },
            results: SearchResults::default(),
            selected: None,
            search_failed: false,
            unavailable: false,
        };
        this.load(0, cx);
        this
    }

    fn send(&self, command: Command) -> Result<(), Failure> {
        self.worker.as_ref().ok_or(Failure::Storage)?.send(command)
    }

    fn load(&mut self, offset: u32, cx: &mut Context<Self>) {
        self.query.generation += 1;
        self.query.offset = offset;
        self.results.begin(&self.query.request());
        self.search_failed = self.send(Command::Search(self.query.clone())).is_err();
        cx.notify();
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        if !self.search.read(cx).is_composing() {
            self.query.term = self.search.read(cx).value().to_string();
            self.load(0, cx);
        }
    }

    fn register(&mut self, cx: &mut Context<Self>) {
        if self.editor.saving || self.unavailable {
            return;
        }
        self.editor.message = match self.editor.draft(cx).parse() {
            Err(FormError::Title) => Some("invalid-title"),
            Err(FormError::Key) => Some("invalid-key"),
            Err(FormError::Year) => Some("invalid-year"),
            Ok((key, work)) => {
                if self.send(Command::Register { key, work }).is_ok() {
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
        match event {
            Event::Registered(Ok(id)) => {
                self.editor = Editor::new(window, cx);
                self.editor.message = Some("saved");
                self.selected = Some(id);
                // The user may have started another search while saving.
                self.load(self.query.offset, cx);
            }
            Event::Registered(Err(error)) => {
                self.editor.saving = false;
                self.editor.message = Some(match error {
                    Failure::DuplicateKey => "duplicate",
                    Failure::InvalidKey => "invalid-key",
                    Failure::Storage => "failed",
                });
            }
            Event::Searched { generation, result } if generation == self.query.generation => {
                match result {
                    Ok(page) => self.results.accept(page),
                    Err(_) => self.search_failed = true,
                }
            }
            Event::Searched { .. } => return,
            Event::OpenFailed => {
                self.unavailable = true;
                if self.editor.saving {
                    self.editor.saving = false;
                    self.editor.message = Some("failed");
                }
            }
        }
        cx.notify();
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
    let path = if let Some(path) = std::env::args_os().nth(1) {
        PathBuf::from(path)
    } else {
        std::fs::create_dir_all("local").map_err(|_| "Library directory unavailable.")?;
        PathBuf::from("local/scrinium.sqlite3")
    };
    let (worker, events) = Worker::start(path).map_err(|_| "Library worker unavailable.")?;
    gpui_kit::application()
        .with_quit_mode(gpui::QuitMode::Explicit)
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            Theme::change(ThemeMode::Light, None, cx);
            Theme::update(cx, |theme| {
                #[cfg(target_os = "linux")]
                {
                    theme.font_family = "BIZ UDPGothic".into();
                }
                theme.primary = rgb(view::ACCENT).into();
                theme.primary_hover = rgb(0x11665b).into();
                theme.primary_active = rgb(0x0c564e).into();
                theme.ring = theme.primary;
                theme.button_primary = theme.primary;
                theme.button_primary_hover = theme.primary_hover;
                theme.button_primary_active = theme.primary_active;
            });
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(1140.), px(752.)),
                    cx,
                ))),
                window_min_size: Some(size(px(930.), px(640.))),
                ..Default::default()
            };
            let opening = gpui_kit::open_window(options, cx, move |window, cx| {
                window.set_window_title("Scrinium Bib");
                cx.new(|cx| LibraryView::new(worker, events, window, cx))
            });
            cx.spawn(async move |_| {
                if opening.await.is_err() {
                    eprintln!("Window unavailable.");
                    std::process::exit(1);
                }
            })
            .detach();
        });
    Ok(())
}

fn main() {
    if let Err(message) = launch() {
        eprintln!("{message}");
        std::process::exit(1);
    }
}
