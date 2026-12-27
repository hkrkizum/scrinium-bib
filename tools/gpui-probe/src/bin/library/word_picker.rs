//! Standalone Word picker. The separate process has no write-capable library
//! worker, startup migration, backup timer, or recent-library side effects.
use reference_application::{PdfFilter, SearchFilter, SearchRequest, SearchSort};
use reference_domain::{Author, Reference};
use reference_storage::{
    SqliteStore,
    advanced::{self, Condition, FlatQuery},
};
use std::{cell::Cell, path::Path, rc::Rc};

#[cfg(test)]
mod tests;

type Finish = Box<dyn FnOnce(Option<Reference>)>;

#[derive(Clone)]
struct Completion(Rc<Cell<Option<Finish>>>);

impl Completion {
    fn new(finish: impl FnOnce(Option<Reference>) + 'static) -> Self {
        Self(Rc::new(Cell::new(Some(Box::new(finish)))))
    }

    fn send(&self, work: Option<Reference>) {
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

const MAX_RESULTS: usize = 40;

// Group ANDed tokens as quoted public-field alternatives. Never interpret
// user-entered operators, regular expressions or field names as query syntax.
fn alternatives(word: &str) -> String {
    let mut fields = vec!["title", "author", "journal", "doi", "pmid", "key"];
    if word.len() == 4 && word.bytes().all(|byte| byte.is_ascii_digit()) {
        fields.push("year");
    }
    let query = FlatQuery {
        any: true,
        terms: fields
            .into_iter()
            .map(|field| Condition {
                field: field.into(),
                value: word.into(),
                ..Default::default()
            })
            .collect(),
    };
    format!("({query})")
}

fn lookup(path: &Path, input: &str) -> Result<Matches, &'static str> {
    if input.len() > 4096 {
        return Err("long");
    }
    let query = input
        .split_whitespace()
        .map(alternatives)
        .collect::<Vec<_>>()
        .join(" AND ");
    let filter = if query.is_empty() {
        SearchFilter::TitleContains("")
    } else {
        advanced::inspect(&query).map_err(|_| "long")?;
        SearchFilter::Advanced(&query)
    };
    let request = SearchRequest {
        filter,
        sort: SearchSort::YearDescending,
        offset: 0,
        limit: u32::MAX,
        generation: 0,
    };
    let error =
        |e: reference_storage::StorageError| if e.is_busy() { "busy" } else { "unavailable" };
    let index = SqliteStore::read_batch_index(path, request, None, PdfFilter::All)
        .map_err(error)?
        .ok_or("narrow")?;
    let total = index.ids.len();
    let works =
        SqliteStore::read_selection(path, &index.ids[..total.min(MAX_RESULTS)]).map_err(error)?;
    Ok(Matches { total, works })
}

fn verify(path: &Path, picked: &Reference) -> bool {
    SqliteStore::read_selection(path, &[picked.id])
        .is_ok_and(|records| records.first() == Some(picked))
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
    App, Bounds, Context, Entity, KeyDownEvent, ScrollStrategy, UniformListScrollHandle, Window,
    WindowBounds, WindowOptions, prelude::*, px, size,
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

/// Open just the citation picker. Deliver at most one selection to the caller.
pub(crate) fn run(
    database: PathBuf,
    document: String,
    position: u32,
    correction: bool,
    finish: impl FnOnce(Option<Reference>) + 'static,
) {
    let completion = Completion::new(finish);
    let fallback = completion.clone();
    gpui_kit::application()
        .with_quit_mode(gpui::QuitMode::Explicit)
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            #[cfg(target_os = "windows")]
            cx.set_text_rendering_mode(gpui::TextRenderingMode::Grayscale);
            crate::theme::install(&crate::config::app().unwrap_or_default(), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(720.), px(540.)),
                    cx,
                ))),
                window_min_size: Some(size(px(540.), px(410.))),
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
                cx.new(|cx| {
                    Picker::new(
                        database, document, position, correction, selection, window, cx,
                    )
                })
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

struct Picker {
    database: PathBuf,
    document: String,
    position: u32,
    correction: bool,
    completion: Completion,
    session: Session,
    input: Entity<InputState>,
    scroll: UniformListScrollHandle,
}

impl Picker {
    fn new(
        database: PathBuf,
        document: String,
        position: u32,
        correction: bool,
        completion: Completion,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(label("hint")));
        cx.subscribe(&input, |this, field, event: &InputEvent, cx| match event {
            InputEvent::Change => this.search(cx),
            InputEvent::PressEnter { .. } if !field.read(cx).is_composing() => this.confirm(cx),
            _ => {}
        })
        .detach();
        input.update(cx, |input, cx| input.focus(window, cx));
        let mut this = Self {
            database,
            document,
            position,
            correction,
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
        let path = self.database.clone();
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

    fn close(&self, result: Option<Reference>, cx: &mut App) {
        self.completion.send(result);
        cx.quit();
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        if self.input.read(cx).is_composing() {
            return;
        }
        let Some(picked) = self.session.current().cloned() else {
            return;
        };
        let generation = self.session.generation;
        self.session.status = Some("checking");
        cx.notify();
        let path = self.database.clone();
        let task = cx.background_spawn(async move { verify(&path, &picked).then_some(picked) });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            // Closing or editing the query while confirmation runs cancels this selection.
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
        if self.input.read(cx).is_composing()
            || key.modifiers.modified()
            || event.prefer_character_input
        {
            return;
        }
        match key.key.as_str() {
            "up" | "down" if self.session.current().is_some() => {
                self.session.move_by(if key.key == "up" { -1 } else { 1 });
                self.scroll
                    .scroll_to_item(self.session.selected, ScrollStrategy::Nearest);
                cx.notify();
            }
            "escape" => self.close(None, cx),
            _ => return,
        }
        window.prevent_default();
        cx.stop_propagation();
    }
}
