//! Standalone Word picker. The separate process has no write-capable library
//! worker, startup migration, backup timer, or recent-library side effects.
mod order;
mod selection;

use self::order::{Adjustment, Order};
pub(crate) use self::selection::Selection;
use reference_domain::{Author, Reference};
use reference_storage::{SqliteStore, StorageError};
use reference_word::protocol::{Mode, Options};
use std::{cell::Cell, path::Path, rc::Rc};

#[cfg(test)]
mod tests;

type Finish = Box<dyn FnOnce(Option<Selection>)>;

#[derive(Clone)]
struct Completion(Rc<Cell<Option<Finish>>>);

impl Completion {
    fn new(finish: impl FnOnce(Option<Selection>) + 'static) -> Self {
        Self(Rc::new(Cell::new(Some(Box::new(finish)))))
    }

    fn send(&self, work: Option<Selection>) {
        if let Some(finish) = self.0.take() {
            finish(work);
        }
    }
}

#[derive(Default)]
struct Matches {
    total: usize,
    works: Vec<Reference>,
}

#[derive(Default)]
struct Session {
    generation: u64,
    matches: Matches,
    selected: usize,
    status: Option<&'static str>,
}

impl Session {
    fn begin(&mut self) -> u64 {
        self.generation += 1;
        self.status = Some("searching");
        self.matches = Matches::default();
        self.selected = 0;
        self.generation
    }

    fn accept(&mut self, generation: u64, result: Result<Matches, &'static str>) {
        if generation != self.generation {
            return;
        }
        self.status = match result {
            Ok(found) => {
                self.matches = found;
                self.matches.works.is_empty().then_some("empty")
            }
            Err(reason) => Some(reason),
        };
    }

    fn current(&self) -> Option<&Reference> {
        if self.status.is_some() {
            return None;
        }
        self.matches.works.get(self.selected)
    }

    fn move_by(&mut self, offset: isize) {
        self.selected = self
            .selected
            .saturating_add_signed(offset)
            .min(self.matches.works.len().saturating_sub(1));
    }
}

const MAX_RESULTS: usize = SqliteStore::WORD_LIMIT;

fn lookup(path: &Path, input: &str) -> Result<Matches, &'static str> {
    SqliteStore::word_candidates(path, input)
        .map(|(total, works)| Matches { total, works })
        .map_err(|e| match e {
            StorageError::InvalidField("word query") => "long",
            e if e.is_busy() => "busy",
            _ => "unavailable",
        })
}

fn verify(path: &Path, picked: &[Reference]) -> bool {
    if picked.is_empty() || picked.len() > order::LIMIT {
        return false;
    }
    let ids = picked.iter().map(|r| r.id).collect::<Vec<_>>();
    SqliteStore::read_selection(path, &ids).is_ok_and(|records| records == picked)
}

fn summary(work: &Reference) -> String {
    let data = &work.bibliography;
    let mut fields = Vec::new();
    if let Some(first) = data.authors.first() {
        let name = match first {
            Author::Person { family, given } => format!("{family} {given}").trim().to_owned(),
            Author::Organization(group) => group.clone(),
        };
        fields.push(if data.authors.len() > 1 {
            format!("{name} et al.")
        } else {
            name
        });
    }
    if let Some(year) = data.year {
        fields.push(year.to_string());
    }
    if let Some(journal) = &data.container_title {
        fields.push(journal.clone());
    }
    fields.push(work.citation_key.as_str().to_owned());
    fields.join("  /  ")
}

mod panel;

use gpui::{
    App, Bounds, Context, Entity, Focusable, KeyDownEvent, ScrollStrategy, UniformListScrollHandle,
    Window, WindowBounds, WindowOptions, prelude::*, px, size,
};
use gpui_kit::component::input::{InputEvent, InputState};
use std::{path::PathBuf, time::Duration};

fn label(key: &'static str) -> &'static str {
    include_str!("word_picker/ja.tsv")
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .find_map(|(name, text)| (name == key).then_some(text))
        .unwrap_or(key)
}

fn library_name(path: &Path) -> String {
    let source = if path
        .file_name()
        .is_some_and(|name| name == "library.sqlite3")
    {
        path.parent().and_then(Path::file_name)
    } else {
        None
    };
    source
        .or_else(|| path.file_name())
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// Exercise the same picker with a synthetic Word destination in debug builds.
#[cfg(debug_assertions)]
pub(crate) fn preview(path: PathBuf) {
    run(
        path,
        "Example.docx".into(),
        42,
        Mode::Insert,
        Selection::default(),
        |result| {
            let selected = result
                .map(|selection| {
                    selection
                        .works
                        .iter()
                        .map(|r| r.id.0.to_string())
                        .collect::<Vec<_>>()
                        .join(",")
                })
                .unwrap_or_else(|| "0".into());
            println!("word-selection={selected}");
        },
    );
}

/// Open just the citation picker. Deliver one ordered selection or cancel.
pub(crate) fn run(
    database: PathBuf,
    document: String,
    position: u32,
    mode: Mode,
    initial: Selection,
    finish: impl FnOnce(Option<Selection>) + 'static,
) {
    let completion = Completion::new(finish);
    let correction = mode == Mode::Correct;
    let destination = Destination {
        database,
        document,
        position,
        mode,
    };
    let fallback = completion.clone();
    gpui_kit::application()
        .with_quit_mode(gpui::QuitMode::Explicit)
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            crate::dismiss::protect_composition(cx);
            #[cfg(target_os = "windows")]
            cx.set_text_rendering_mode(gpui::TextRenderingMode::Grayscale);
            crate::theme::install(&crate::config::app().unwrap_or_default(), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    if correction {
                        size(px(720.), px(540.))
                    } else {
                        size(px(960.), px(610.))
                    },
                    cx,
                ))),
                window_min_size: Some(if correction {
                    size(px(540.), px(410.))
                } else {
                    size(px(760.), px(530.))
                }),
                ..crate::window_options()
            };
            let timeout = completion.clone();
            cx.spawn(async move |cx| {
                cx.background_executor()
                    .timer(Duration::from_secs(110))
                    .await;
                timeout.send(None);
                cx.update(|cx| cx.quit());
            })
            .detach();
            let selection = completion.clone();
            let opening = gpui_kit::open_window(options, cx, move |window, cx| {
                window.set_window_title("Scrinium Bib - Word");
                let close = selection.clone();
                window.on_window_should_close(cx, move |_, cx| {
                    close.send(None);
                    cx.quit();
                    true
                });
                cx.new(|cx| Picker::new(destination, initial, selection, window, cx))
            });
            cx.spawn(async move |cx| {
                if opening.await.is_err() {
                    completion.send(None);
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
        });
    fallback.send(None);
}

struct Destination {
    database: PathBuf,
    document: String,
    position: u32,
    mode: Mode,
}

struct Picker {
    destination: Destination,
    order: Order<Reference>,
    fields: [Entity<InputState>; 3],
    suppress: [bool; 3],
    order_scroll: UniformListScrollHandle,
    completion: Completion,
    session: Session,
    input: Entity<InputState>,
    scroll: UniformListScrollHandle,
}

impl Picker {
    fn new(
        destination: Destination,
        initial: Selection,
        completion: Completion,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(label("hint")));
        cx.subscribe(&input, |this, field, event: &InputEvent, cx| match event {
            InputEvent::Change => this.search(cx),
            InputEvent::PressEnter {
                secondary: true, ..
            } => this.add_candidate(cx),
            InputEvent::PressEnter { .. } if !field.read(cx).is_composing() => this.confirm(cx),
            _ => {}
        })
        .detach();
        input.update(cx, |input, cx| input.focus(window, cx));
        let options = initial.options;
        let fields = [options.page, options.prefix, options.suffix].map(|value| {
            let field = cx.new(|cx| InputState::new(window, cx).default_value(value));
            cx.subscribe(&field, |this, _, event: &InputEvent, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => this.confirm(cx),
                _ => {}
            })
            .detach();
            field
        });
        let mut this = Self {
            destination,
            fields,
            suppress: [
                options.suppress_author,
                options.suppress_year,
                options.suppress_title,
            ],
            order: Order::new(initial.works),
            order_scroll: UniformListScrollHandle::new(),
            completion,
            input,
            session: Session::default(),
            scroll: UniformListScrollHandle::new(),
        };
        this.search(cx);
        this
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let generation = self.session.begin();
        cx.notify();
        let query = self.input.read(cx).value().to_string();
        let path = self.destination.database.clone();
        cx.spawn(async move |view, cx| {
            if !query.is_empty() {
                cx.background_executor()
                    .timer(Duration::from_millis(145))
                    .await;
            }
            if !matches!(
                view.update(cx, |this, _| this.session.generation == generation),
                Ok(true)
            ) {
                return;
            }
            let found = cx
                .background_spawn(async move { lookup(&path, &query) })
                .await;
            // The picker may have closed while the read-only lookup was running.
            let _ = view.update(cx, |this, cx| {
                this.session.accept(generation, found);
                if this.session.generation == generation {
                    this.scroll.scroll_to_item(0, ScrollStrategy::Top);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn close(&self, result: Option<Selection>, cx: &mut App) {
        self.completion.send(result);
        cx.quit();
    }

    fn options(&self, cx: &App) -> Options {
        let [page, prefix, suffix] = self
            .fields
            .each_ref()
            .map(|field| field.read(cx).value().to_string());
        let [suppress_author, suppress_year, suppress_title] = self.suppress;
        Options {
            page,
            prefix,
            suffix,
            suppress_author,
            suppress_year,
            suppress_title,
        }
    }

    fn composing(&self, cx: &App) -> bool {
        self.input.read(cx).is_composing() || self.fields.iter().any(|f| f.read(cx).is_composing())
    }

    fn ready(&self, cx: &App) -> bool {
        !self.composing(cx)
            && !matches!(self.session.status, Some("checking" | "searching"))
            && self.options(cx).validate().is_ok()
            && !self.order.selection(self.session.current()).is_empty()
    }

    fn add_candidate(&mut self, cx: &mut Context<Self>) {
        if self.destination.mode != Mode::Correct
            && !self.composing(cx)
            && let Some(candidate) = self.session.current()
            && self.order.add(candidate, |a, b| a.id == b.id)
        {
            self.order_scroll
                .scroll_to_item(self.order.active, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.add_candidate(cx);
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    fn adjust(&mut self, index: usize, change: Adjustment, cx: &mut Context<Self>) {
        if self.session.status == Some("checking") || self.composing(cx) {
            return;
        }
        self.order.adjust(index, change);
        if !self.order.items.is_empty() {
            self.order_scroll
                .scroll_to_item(self.order.active, ScrollStrategy::Nearest);
        }
        if self.session.status == Some("changed") {
            self.search(cx);
        }
        cx.notify();
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        if !self.ready(cx) {
            return;
        }
        let picked = Selection {
            works: self.order.selection(self.session.current()).to_vec(),
            options: self.options(cx),
        };
        let generation = self.session.generation;
        self.session.status = Some("checking");
        cx.notify();
        let path = self.destination.database.clone();
        let task =
            cx.background_spawn(async move { verify(&path, &picked.works).then_some(picked) });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            // The picker may have closed while rereading a citation.
            let _ = view.update(cx, |this, cx| {
                if generation != this.session.generation {
                    return;
                }
                if result.is_some() {
                    this.close(result, cx);
                } else {
                    this.session.status = Some("changed");
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        if self.composing(cx) || event.prefer_character_input {
            return;
        }
        let mods = &key.modifiers;
        let search = self.input.read(cx).focus_handle(cx).is_focused(window);
        if mods.control && !mods.alt && !mods.platform && self.destination.mode != Mode::Correct {
            match (mods.shift, key.key.as_str()) {
                (false, "enter") if search => self.add(window, cx),
                (true, "up") => self.adjust(self.order.active, Adjustment::Up, cx),
                (true, "down") => self.adjust(self.order.active, Adjustment::Down, cx),
                (true, "delete") => self.adjust(self.order.active, Adjustment::Remove, cx),
                _ => return,
            }
        } else if !mods.modified() {
            match key.key.as_str() {
                "up" | "down" if search && self.session.current().is_some() => {
                    self.session.move_by(if key.key == "up" { -1 } else { 1 });
                    self.scroll
                        .scroll_to_item(self.session.selected, ScrollStrategy::Nearest);
                    cx.notify();
                }
                "escape" => self.close(None, cx),
                _ => return,
            }
        } else {
            return;
        }
        window.prevent_default();
        cx.stop_propagation();
    }
}
