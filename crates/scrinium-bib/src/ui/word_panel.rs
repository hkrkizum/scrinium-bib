//! Local manuscript previews. Background tasks own the input snapshot, never the UI.

mod details;
#[cfg(debug_assertions)]
pub(crate) mod exercise;
mod export;
mod find;
mod live;
mod pages;
mod reading;
mod sources;
mod state;
mod view;
mod watch;
mod zoom;

use self::{
    sources::Target,
    state::{Mode, Session, Trigger},
};
use crate::services::word_documents::{Failure, Output, Preview, Rendering, inspect, styles};
use gpui::{
    App, Bounds, Context, Entity, PathPromptOptions, SharedString, Window, WindowBounds,
    WindowOptions, prelude::*, px, size,
};
use gpui_kit::component::{
    IndexPath,
    input::{InputEvent, InputState, TextareaState},
    select::{SearchableVec, SelectEvent, SelectItem, SelectState},
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime},
};

pub(crate) use crate::services::word_documents::label;

fn rendering<'a>(style: &'a str, locale: &'a str) -> Rendering<'a> {
    Rendering {
        directory: crate::ui::styles::catalog_dir(),
        style,
        locale,
        warning: crate::ui::styles::text::warning,
    }
}

impl crate::ui::LibraryView {
    /// Open the active manuscript or review a standalone managed copy.
    pub(crate) fn open_word_manuscript(&self, cx: &mut Context<Self>) {
        let target = self
            .active_manuscript_project()
            .and_then(|p| Target::new(self.database.clone(), p));
        open(&self.prefs.library, target, cx);
    }
}

fn open(
    prefs: &crate::config::LibraryConfig,
    target: Option<Target>,
    cx: &mut Context<crate::ui::LibraryView>,
) {
    let preferred = prefs.style_id.clone();
    let locale = prefs.style_locale.clone();
    let mut bounds = Bounds::centered(None, size(px(680.), px(800.)), cx);
    if let Some(display) = cx.primary_display() {
        let screen = display.visible_bounds();
        bounds.size.width = (screen.size.width * 0.48).clamp(px(400.), px(740.));
        bounds.size.height = (screen.size.height - px(72.)).clamp(px(420.), px(970.));
        bounds.origin.x =
            screen.origin.x + (screen.size.width - bounds.size.width - px(12.)).max(px(0.));
        bounds.origin.y =
            screen.origin.y + ((screen.size.height - bounds.size.height) * 0.5).max(px(0.));
    }
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(400.), px(420.))),
        ..crate::ui::window_options()
    };
    let opening = crate::ui::dock::open(options, label("title"), cx, move |window, cx| {
        cx.new(|cx| Panel::new(preferred, locale, target, window, cx))
    });
    crate::ui::feedback::observe_window(
        cx.weak_entity(),
        crate::policy::keymap::Action::Preview,
        opening,
        cx,
    );
}

#[derive(Clone)]
struct Style(String, String);

impl SelectItem for Style {
    type Value = String;

    fn value(&self) -> &String {
        &self.0
    }

    fn title(&self) -> SharedString {
        self.1.clone().into()
    }

    fn matches(&self, query: &str) -> bool {
        let query = query.trim().to_lowercase();
        self.1.to_lowercase().contains(&query) || self.0.to_lowercase().contains(&query)
    }
}

type Catalog = SearchableVec<Style>;
type Stamp = (SystemTime, u64);

#[derive(Clone, PartialEq, Eq)]
struct LibraryStamp {
    database: Stamp,
    wal: Option<Stamp>,
    journals: Option<Stamp>,
}

impl LibraryStamp {
    fn read(target: &Target) -> Result<Self, Failure> {
        let db = target.database();
        let mut wal = db.as_os_str().to_os_string();
        wal.push("-wal");
        let journals = match target.dictionary.symlink_metadata() {
            Ok(meta) if meta.is_file() => Some((
                meta.modified()
                    .map_err(|_| Failure::Label("journal-error"))?,
                meta.len(),
            )),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
            _ => return Err(Failure::Label("journal-error")),
        };
        Ok(Self {
            database: stamp(db)?,
            wal: stamp(Path::new(&wal)).ok(),
            journals,
        })
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Observation {
    file: Stamp,
    catalog: Option<Stamp>,
    project: Option<crate::services::publishing::projects::Project>,
    library: Option<LibraryStamp>,
}

impl Observation {
    fn read(path: &Path, target: Option<&Target>) -> Result<Self, Failure> {
        let file = stamp(path)?;
        let project = target.map(Target::current).transpose()?;
        let library = target.map(LibraryStamp::read).transpose()?;
        Ok(Self {
            file,
            catalog: stamp(&crate::ui::styles::catalog_dir().join("catalog.json")).ok(),
            project,
            library,
        })
    }
}

fn stamp(path: &Path) -> Result<Stamp, Failure> {
    let meta = path.symlink_metadata().map_err(|_| Failure::Missing)?;
    if !meta.is_file() {
        return Err(Failure::Label("invalid"));
    }
    Ok((meta.modified().map_err(|_| Failure::Missing)?, meta.len()))
}

struct Comparison {
    preview: Arc<Preview>,
    original: Entity<TextareaState>,
    formatted: Entity<TextareaState>,
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Tray {
    Closed,
    Settings,
    Export,
}

impl Tray {
    fn initial(has_source: bool) -> Self {
        if has_source {
            Self::Closed
        } else {
            Self::Settings
        }
    }
    fn toggle(self, next: Self) -> Self {
        if self == next { Self::Closed } else { next }
    }
}

enum Notice {
    Reading,
    Ready,
    Key(&'static str),
    Error(Failure),
    Text(String),
}

impl Notice {
    fn text(&self) -> &str {
        match self {
            Self::Reading => label("reading"),
            Self::Ready => label("ready"),
            Self::Key(key) => label(key),
            Self::Error(e) => e.label(),
            Self::Text(text) => text,
        }
    }
}

struct Panel {
    entering: bool,
    number: Entity<InputState>,
    find: find::Find,
    tray: Tray,
    text_scale: u16,
    target: Option<Target>,
    preferred: String,
    locale: String,
    source: Option<PathBuf>,
    path: Entity<InputState>,
    catalog: Option<Entity<SelectState<Catalog>>>,
    session: Session,
    observed: Option<Observation>,
    watch: watch::Watch,
    comparison: Option<Comparison>,
    live: Option<live::Live>,
    pages: pages::Pages,
    details: details::Details,
    locked: bool,
    notice: Notice,
    failed: bool,
}

impl Panel {
    fn new(
        preferred: String,
        locale: String,
        target: Option<Target>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        zoom::listen(window, cx);
        cx.on_release(|this, cx| {
            this.save_position();
            this.pages.stop(cx);
        })
        .detach();
        crate::ui::dismiss::on_escape(window, cx, |this, window, cx| {
            if this.locked {
                return;
            }
            if this.entering {
                this.entering = false;
                window.blur(cx);
                cx.notify();
            } else if this.find.open {
                this.close_find(window, cx);
            } else if this.details.open() && (this.showing_pages() || this.showing_body()) {
                this.details = details::Details::default();
                cx.notify();
            } else if this.tray != Tray::Closed && this.live.is_some() {
                this.toggle(this.tray, window, cx);
            } else {
                crate::ui::dock::close(window, cx);
            }
        });
        let path = cx.new(|cx| InputState::new(window, cx).placeholder(label("input")));
        let source = target.as_ref().map(|p| p.path.clone());
        if let Some(input_path) = &source {
            path.update(cx, |input, cx| {
                input.set_value(input_path.to_string_lossy().to_string(), window, cx)
            });
        }
        cx.subscribe_in(
            &path,
            window,
            |this, input, event: &InputEvent, window, cx| {
                let field = input.read(cx);
                if this.blocked() {
                    return;
                }
                match event {
                    InputEvent::Change => {
                        let path = field.value().to_string();
                        if this
                            .source
                            .as_ref()
                            .is_none_or(|p| p.to_string_lossy() != path)
                        {
                            this.reset_source(cx);
                            this.source = None;
                            this.notify(Notice::Key("confirm-path"), false, cx);
                        }
                    }
                    InputEvent::PressEnter { .. } if !field.is_composing() => {
                        this.commit_path(Trigger::Changed, window, cx);
                    }
                    _ => {}
                }
            },
        )
        .detach();
        if source.is_none() {
            path.update(cx, |input, cx| input.focus(window, cx));
        }
        let mut panel = Self {
            entering: false,
            number: Self::page_input(window, cx),
            find: find::Find::new(window, cx),
            tray: Tray::initial(source.is_some()),
            text_scale: 100,
            preferred,
            locale,
            source,
            target,
            path,
            catalog: None,
            session: Session::default(),
            observed: None,
            watch: watch::Watch::default(),
            comparison: None,
            live: None,
            pages: pages::Pages::default(),
            details: details::Details::default(),
            locked: false,
            notice: Notice::Key("initial"),
            failed: false,
        };
        panel.load_catalog(window, cx);
        let origin = window.window_handle();
        cx.spawn(async move |view, cx| {
            let mut parked = false;
            loop {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                let Ok(host) = view.update(cx, |this, cx| {
                    let host = crate::widgets::dismiss::visible(cx.entity_id(), origin, cx);
                    if host.is_none() && !parked {
                        this.session.stop_poll();
                        this.watch = watch::Watch::default();
                        this.pages.stop(cx);
                        parked = true;
                    }
                    host
                }) else {
                    break;
                };
                let Some(host) = host else { continue };
                let _ = host.update(cx, |_, window, cx| {
                    let _ = view.update(cx, |this, cx| {
                        if parked
                            && this.showing_pages()
                            && let Some(c) = &this.comparison
                        {
                            this.pages.show(c.preview.clone(), cx);
                        }
                        parked = false;
                        if this.session.mode != Mode::Auto || this.source.is_none() {
                            this.watch = watch::Watch::default();
                        } else if !this.locked {
                            this.read(Trigger::Poll, window, cx);
                        }
                    });
                });
            }
        })
        .detach();
        panel
    }

    fn notify(&mut self, message: Notice, failed: bool, cx: &mut Context<Self>) {
        self.notice = message;
        self.failed = failed;
        cx.notify();
    }

    fn toggle(&mut self, tray: Tray, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.open {
            self.close_find(window, cx);
        }
        self.tray = self.tray.toggle(tray);
        if self.tray != Tray::Settings {
            window.blur(cx);
        }
        cx.notify();
    }

    fn blocked(&self) -> bool {
        self.locked || self.session.mode == Mode::Hold
    }

    fn load_catalog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.blocked() {
            return;
        }
        self.locked = true;
        self.notify(Notice::Key("loading"), false, cx);
        let id = self.preferred.clone();
        let task =
            cx.background_spawn(async move { styles(&crate::ui::styles::catalog_dir(), &id) });
        cx.spawn_in(window, async move |view, cx| {
            let entries = task.await;
            // The independent window can close during catalog resolution.
            let _ = view.update_in(cx, |this, window, cx| {
                this.locked = false;
                let rows = match entries {
                    Ok(rows) if !rows.is_empty() => rows,
                    Ok(_) => return this.notify(Notice::Key("no-styles"), true, cx),
                    Err(error) => return this.notify(Notice::Error(error), true, cx),
                };
                let choices: Vec<_> = rows
                    .into_iter()
                    .map(|(id, title)| Style(id, title))
                    .collect();
                let selector = cx.new(|cx| {
                    SelectState::new(Catalog::new(choices), Some(IndexPath::new(0)), window, cx)
                        .searchable(true)
                });
                cx.subscribe_in(
                    &selector,
                    window,
                    |this, owner, event: &SelectEvent<Catalog>, window, cx| {
                        if !this.blocked()
                            && this.catalog.as_ref() == Some(owner)
                            && matches!(event, SelectEvent::Confirm(_))
                        {
                            this.read(Trigger::Changed, window, cx);
                        }
                    },
                )
                .detach();
                this.catalog = Some(selector);
                this.read(Trigger::Changed, window, cx);
            });
        })
        .detach();
    }

    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.blocked() {
            return;
        }
        let pending = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(label("open").into()),
        });
        self.locked = true;
        cx.notify();
        cx.spawn_in(window, async move |view, cx| {
            let answer = pending.await;
            // Never open a file after its destination panel has gone away.
            let _ = view.update_in(cx, |this, window, cx| {
                this.locked = false;
                cx.notify();
                match answer {
                    Ok(Ok(Some(paths))) => {
                        let Some(path) = paths.into_iter().next() else {
                            return;
                        };
                        this.path.update(cx, |input, cx| {
                            input.set_value(path.to_string_lossy().to_string(), window, cx)
                        });
                        if this.source.as_ref() != Some(&path) {
                            this.reset_source(cx);
                        }
                        this.source = Some(path);
                        this.read(Trigger::Changed, window, cx);
                    }
                    Ok(Ok(None)) => {}
                    _ => this.notify(Notice::Key("manual-path"), true, cx),
                }
            });
        })
        .detach();
    }

    fn commit_path(&mut self, trigger: Trigger, window: &mut Window, cx: &mut Context<Self>) {
        if self.blocked() || self.path.read(cx).is_composing() {
            return;
        }
        if self.source.is_none() {
            self.source = Some(PathBuf::from(self.path.read(cx).value().trim()));
        }
        self.read(trigger, window, cx);
    }

    fn policy(&mut self, next: Mode, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked {
            return;
        }
        if self.session.mode == Mode::Hold {
            self.session.resume();
        } else if self.session.mode != next {
            self.session.select(next);
        } else {
            return;
        }
        if self.session.mode == Mode::Hold {
            self.notify(Notice::Key("paused"), false, cx);
        } else {
            self.read(Trigger::Changed, window, cx);
        }
    }

    fn read(&mut self, trigger: Trigger, window: &mut Window, cx: &mut Context<Self>) {
        if self.blocked() {
            return;
        }
        if trigger != Trigger::Poll {
            self.observed = None;
            self.session.invalidate();
        }
        let Some(path) = self.source.clone() else {
            return self.notify(Notice::Key("initial"), false, cx);
        };
        if crate::services::publishing::projects::ProjectFormat::manuscript(&path).is_none() {
            self.source = None;
            return self.notify(Notice::Key("invalid"), true, cx);
        }
        let Some(style) = self
            .catalog
            .as_ref()
            .and_then(|field| field.read(cx).selected_value().cloned())
        else {
            return self.notify(Notice::Key("no-styles"), true, cx);
        };
        let Some(ticket) = self.session.begin(trigger) else {
            if trigger != Trigger::Poll {
                self.notify(Notice::Key("manual-refresh"), false, cx);
            }
            return;
        };
        let verify = self.session.mode == Mode::Auto && self.watch.listen(&path, window, cx);
        // A failed parse must be retried even if the last visible preview
        // happens to match the file again after the user repairs it.
        let snapshot = self
            .comparison
            .as_ref()
            .filter(|_| verify && self.session.current)
            .map(|c| c.preview.clone());
        let baseline = self.observed.clone();
        let target = self.target.as_ref().filter(|t| t.path == path).cloned();
        let locale = self.locale.clone();
        if trigger != Trigger::Poll {
            self.pages.supersede(cx);
            self.notify(Notice::Reading, false, cx);
        }
        let executor = cx.background_executor().clone();
        let cancel = self.session.cancellation();
        let task = cx.background_spawn(async move {
            let cancelled = || cancel.load(std::sync::atomic::Ordering::Acquire);
            let load = || {
                if cancelled() {
                    return Ok(None);
                }
                let before = Observation::read(&path, target.as_ref())?;
                if Some(&before) == baseline.as_ref()
                    && (!verify || snapshot.as_ref().is_some_and(|p| p.source_current()))
                {
                    return Ok(None);
                }
                if cancelled() {
                    return Ok(None);
                }
                let loaded = if let Some((t, p)) = target.as_ref().zip(before.project.as_ref()) {
                    t.inspect(p, &style, &locale)
                } else {
                    inspect(&path, rendering(&style, &locale))
                };
                if cancelled() {
                    return Ok(None);
                }
                if Observation::read(&path, target.as_ref())? != before {
                    return Err(Failure::Document(reference_word_docx::Error::Changed));
                }
                Ok(Some((before, loaded)))
            };
            match load() {
                Err(e) | Ok(Some((_, Err(e)))) if !cancelled() && e.retryable() => {
                    executor.timer(Duration::from_millis(200)).await;
                    load()
                }
                result => result,
            }
        });
        cx.spawn_in(window, async move |view, cx| {
            let answer = task.await;
            // A change to the document, style, or policy cancels older reads.
            let _ = view.update_in(cx, |this, window, cx| {
                let valid = match &answer {
                    Ok(None) => this.session.current,
                    Ok(Some((_, loaded))) => loaded.is_ok(),
                    Err(_) => false,
                };
                if !this.session.finish(ticket, valid) {
                    if this.session.due() {
                        this.read(Trigger::Poll, window, cx);
                    }
                    return;
                }
                match answer {
                    Ok(None) => {}
                    Err(error) => {
                        this.observed = None;
                        this.notify(Notice::Error(error), true, cx);
                    }
                    Ok(Some((stamp, result))) => {
                        this.observed = Some(stamp);
                        let preview = match result {
                            Ok(preview) => Arc::new(preview),
                            Err(error) => {
                                if error.discard_observation() {
                                    this.observed = None;
                                }
                                return this.notify(Notice::Error(error), true, cx);
                            }
                        };
                        let original = cx.new(|cx| {
                            TextareaState::new(window, cx).default_value(preview.before.clone())
                        });
                        let formatted = cx.new(|cx| {
                            TextareaState::new(window, cx).default_value(preview.after.clone())
                        });
                        let blocked = preview.allowed.is_empty();
                        let status = match &preview.reading {
                            Some(r) if !r.issues.is_empty() => Notice::Key("check-diagnostics"),
                            Some(r) if r.sites.is_empty() => Notice::Key("draft-empty"),
                            _ if blocked => Notice::Key("unavailable"),
                            _ => Notice::Ready,
                        };
                        if let Some(file) = this.source.as_ref().and_then(|p| p.file_name())
                            && !crate::ui::dock::is_main(window, cx)
                        {
                            window.set_window_title(&format!(
                                "{} - {}",
                                file.to_string_lossy(),
                                label("title")
                            ));
                        }
                        this.install(&preview, window, cx);
                        this.comparison = Some(Comparison {
                            preview,
                            original,
                            formatted,
                        });
                        this.reload_find(window, cx);
                        this.notify(status, blocked, cx);
                    }
                }
            });
        })
        .detach();
    }
}

/// Exercise the same save gates without a display or Office installation.
#[cfg(debug_assertions)]
pub(crate) fn exercise(path: &Path, dir: &Path) -> crate::services::word_documents::Result<()> {
    let style = "http://www.zotero.org/styles/nlm-citation-sequence";
    let native = inspect(path, rendering(style, "en-US"))?;
    let csl = dir.join(Output::Csl.suffix());
    native.save(Output::Csl, &csl)?;
    let reread = inspect(&csl, rendering(style, "en-US"))?;
    if reread.allowed.contains(&Output::WordStandard)
        || reread.counts != native.counts
        || reread.after != native.after
    {
        return Err(Failure::Label("mismatch"));
    }
    reread.save(Output::Submission, &dir.join(Output::Submission.suffix()))?;
    reread.save(Output::BibTex, &dir.join("recovered.bib"))?;
    native.save(
        Output::WordStandard,
        &dir.join(Output::WordStandard.suffix()),
    )?;
    Ok(())
}
