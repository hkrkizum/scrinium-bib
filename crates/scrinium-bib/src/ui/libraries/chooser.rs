//! One chooser for first launch, recovery and switching from a running library.

use std::{
    path::{Path, PathBuf},
    process::Command,
};

use super::paths::Relocation;
use crate::ui::theme::rgb;
use gpui::{
    AnyWindowHandle, App, Bounds, Context, Entity, PathPromptOptions, WeakEntity, Window,
    WindowBounds, WindowOptions, div, prelude::*, px, size,
};
use gpui_kit::component::{
    WindowExt as _,
    input::{InputEvent, InputState},
};

use super::{create, existing, legacy, relocate, switch_allowed};
use crate::ui::{LibraryView, config, label};

mod view;

const DEFAULT_NAME: &str = "scrinium.sqlite3";

#[derive(Clone, Copy, Eq, PartialEq)]
enum Mode {
    Open,
    Create,
    Relocate,
}

struct Chooser {
    owner: Option<WeakEntity<LibraryView>>,
    current: Option<PathBuf>,
    directory: PathBuf,
    recent: Vec<PathBuf>,
    mode: Mode,
    path: Entity<InputState>,
    busy: bool,
    error: Option<&'static str>,
    copy: Option<Relocation>,
}

enum Outcome {
    Open(PathBuf),
    Copied(Relocation),
}

/// Present the selected path and failure, without opening any fallback library.
pub(super) fn show(
    owner: Option<WeakEntity<LibraryView>>,
    failed: Option<PathBuf>,
    error: Option<&'static str>,
    cx: &mut App,
) {
    let caller = owner.clone();
    let startup = owner.is_none();
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(750.), px(590.)),
            cx,
        ))),
        window_min_size: Some(size(px(570.), px(425.))),
        ..crate::ui::window_options()
    };
    let opening = gpui_kit::open_window(options, cx, move |window, cx| {
        window.set_window_title(title(startup));
        cx.new(|cx: &mut Context<Chooser>| {
            let closing = cx.entity();
            window.on_window_should_close(cx, move |_, cx| {
                if closing.read(cx).busy {
                    return false;
                }
                if startup {
                    cx.quit();
                }
                true
            });
            crate::ui::dismiss::on_escape(window, cx, move |this, window, cx| {
                if !this.busy {
                    if startup {
                        cx.quit();
                    }
                    window.remove_window();
                }
            });
            let current = owner
                .as_ref()
                .and_then(|v| v.upgrade())
                .map(|v| v.read(cx).database.clone());
            let directory = config::app().unwrap_or_default().default_directory;
            let mut recent = config::recent();
            if recent.is_empty()
                && legacy().is_file()
                && let Ok(old) = std::path::absolute(legacy())
            {
                recent.push(old);
            }
            recent.retain(|p| Some(p) != current.as_ref());
            let path = cx.new(|cx| {
                InputState::new(window, cx).default_value(
                    failed
                        .as_deref()
                        .and_then(Path::to_str)
                        .unwrap_or_default()
                        .to_owned(),
                )
            });
            cx.subscribe_in(
                &path,
                window,
                |this, input, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::Change)
                        && let Some(report) = &this.copy
                        && report.database != Path::new(input.read(cx).value().as_ref())
                    {
                        // A verified copy report applies only to that exact destination.
                        this.copy = None;
                        cx.notify();
                    }
                    if !this.busy
                        && !input.read(cx).is_composing()
                        && matches!(event, InputEvent::PressEnter { .. })
                    {
                        this.submit(window, cx);
                    }
                },
            )
            .detach();
            Chooser {
                owner,
                current,
                directory,
                recent,
                mode: Mode::Open,
                path,
                busy: false,
                error,
                copy: None,
            }
        })
    });
    if let Some(caller) = caller {
        return crate::ui::feedback::observe_window(
            caller,
            crate::policy::keymap::Action::Library,
            opening,
            cx,
        );
    }
    cx.spawn(async move |cx| {
        if opening.await.is_err() {
            eprintln!("Library chooser unavailable.");
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
}

fn title(startup: bool) -> &'static str {
    label(if startup {
        "library-choose"
    } else {
        "library-manager"
    })
}

impl Chooser {
    fn set_path(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = path.to_str() else {
            self.error = Some("library-invalid");
            cx.notify();
            return;
        };
        self.path
            .update(cx, |value, cx| value.set_value(text.to_owned(), window, cx));
        self.error = None;
        self.copy = None;
        cx.notify();
    }

    fn select(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.mode == mode {
            return;
        }
        let path = match mode {
            Mode::Open | Mode::Relocate => PathBuf::new(),
            Mode::Create => self.directory.join(DEFAULT_NAME),
        };
        self.mode = mode;
        self.set_path(&path, window, cx);
    }

    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let open = self.mode == Mode::Open;
        let create = self.mode == Mode::Create;
        let save = create.then(|| cx.prompt_for_new_path(&self.directory, Some(DEFAULT_NAME)));
        let find = (!create).then(|| {
            cx.prompt_for_paths(PathPromptOptions {
                files: open,
                directories: !open,
                multiple: false,
                prompt: Some(label("library-browse").into()),
            })
        });
        self.busy = true;
        cx.notify();
        cx.spawn_in(window, async move |view, cx| {
            let answer = if let Some(save) = save {
                save.await
            } else if let Some(find) = find {
                find.await
                    .map(|result| result.map(|paths| paths.and_then(|mut files| files.pop())))
            } else {
                return;
            };
            // A closed picker has no remaining input to update.
            let _ = view.update_in(cx, |this, window, cx| {
                this.busy = false;
                match answer {
                    Ok(Ok(Some(path))) => this.set_path(&path, window, cx),
                    Ok(Ok(None)) => (),
                    _ => this.error = Some("library-picker-error"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    // Check both before starting a task and immediately before switching. A
    // user can reopen an editor or start an import while a DB is validated.
    fn parent(
        &self,
        window: &Window,
        cx: &mut App,
    ) -> Result<Option<AnyWindowHandle>, &'static str> {
        let Some(owner) = &self.owner else {
            return Ok(None);
        };
        let mut others = cx.windows();
        others.retain(|w| w.window_id() != window.window_handle().window_id());
        let clean = owner.upgrade().is_some_and(|v| v.read(cx).can_switch(cx));
        if switch_allowed(others.len(), clean)
            && let Some(parent) = others.pop()
            && parent
                .update(cx, |_, win, cx| !win.has_active_dialog(cx))
                .unwrap_or(false)
        {
            owner
                .update(cx, |library, _| library.layout.flush())
                .map_err(|_| "library-in-use")?
                .map_err(|_| "preset-write-error")?;
            return Ok(Some(parent));
        }
        Err("library-in-use")
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.path.read(cx).is_composing() {
            return;
        }
        let text = self.path.read(cx).value();
        if text.trim().is_empty() {
            self.error = Some("library-invalid");
            cx.notify();
            return;
        }
        let target = if self.mode == Mode::Create {
            self.directory.join(text.as_ref())
        } else {
            PathBuf::from(text.as_ref())
        };
        if let Err(error) = self.parent(window, cx) {
            self.error = Some(error);
            cx.notify();
            return;
        }
        self.busy = true;
        self.error = None;
        let mode = self.mode;
        let source = self.current.clone();
        let task = cx.background_executor().spawn(async move {
            match mode {
                Mode::Open => existing(&target).map(Outcome::Open),
                Mode::Create => create(&target).map(Outcome::Open),
                Mode::Relocate => relocate(source.as_deref().ok_or("library-invalid")?, &target)
                    .map(Outcome::Copied),
            }
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = task.await;
            // If the application is exiting, never launch another process.
            let _ = view.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(Outcome::Copied(report)) => {
                        this.mode = Mode::Open;
                        this.set_path(&report.database, window, cx);
                        this.copy = Some(report);
                    }
                    Ok(Outcome::Open(db)) => {
                        this.mode = Mode::Open;
                        this.set_path(&db, window, cx);
                        this.error = this.open(db, window, cx).err();
                    }
                    Err(key) => this.error = Some(key),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn open(&self, db: PathBuf, window: &mut Window, cx: &mut App) -> Result<(), &'static str> {
        if let Some(parent) = self.parent(window, cx)? {
            let failure = "library-relaunch-error";
            let exe = std::env::current_exe().map_err(|_| failure)?;
            // The replacement process outlives the parent by design.
            let _replacement = Command::new(exe)
                .arg("--open-existing")
                .arg(db)
                .spawn()
                .map_err(|_| failure)?;
            // Removing the original triggers the normal worker drain before exit.
            parent
                .update(cx, |_, win, _| win.remove_window())
                .map_err(|_| failure)?;
        } else {
            crate::ui::open_library(db, cx);
        }
        window.remove_window();
        Ok(())
    }
}
