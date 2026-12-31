//! Opt in to a new or reviewed bibliography. Never edit the manuscript or its YAML.
use super::{
    Format, LibraryView, Path, PathBuf, label, store, style_clipboard, suggest_path, yaml,
};
use crate::ui::theme::{ACCENT, ERROR, TINT, rgb};
use gpui::{Context, Entity, WeakEntity, Window, div, prelude::*, px};
use gpui_kit::component::{
    Disableable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    v_flex,
};
use std::cell::Cell;

mod impact;
mod markers;
use self::markers::MarkerFields;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    New,
    Existing,
    Manuscript,
}

impl Mode {
    fn hint(self) -> &'static str {
        label(if self == Self::Manuscript {
            "project-word-hint"
        } else {
            "project-path-hint"
        })
    }
}

struct Create {
    owner: WeakEntity<LibraryView>,
    db: PathBuf,
    name: Entity<InputState>,
    path: Entity<InputState>,
    format: Format,
    mode: Mode,
    editing: Option<store::Project>,
    markers: MarkerFields,
    impact: Option<impact::Impact>,
    seed: Option<store::Seed>,
    candidates: Vec<PathBuf>,
    busy: bool,
    error: Option<&'static str>,
}

impl LibraryView {
    pub(crate) fn create_project(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.start_project(false, window, cx);
    }
    pub(crate) fn start_project(
        &self,
        existing: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.project_dialog(
            if existing { Mode::Existing } else { Mode::New },
            None,
            window,
            cx,
        );
    }

    pub(crate) fn create_manuscript_project(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.project_dialog(Mode::Manuscript, None, window, cx);
    }

    pub(super) fn edit_syntax(
        &self,
        p: &store::Project,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if p.is_manuscript() {
            self.project_dialog(Mode::Manuscript, Some(p.clone()), window, cx);
        }
    }

    fn project_dialog(
        &self,
        mode: Mode,
        editing: Option<store::Project>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.opened || self.unavailable || self.writing.busy() || window.has_active_dialog(cx) {
            return;
        }
        let name = cx.new(|cx| InputState::new(window, cx).placeholder(label("project-example")));
        let path = cx.new(|cx| InputState::new(window, cx).placeholder(mode.hint()));
        let owner = cx.weak_entity();
        let form = cx.new(|cx| {
            cx.subscribe_in(
                &path,
                window,
                |this: &mut Create, input, event, window, cx| match event {
                    InputEvent::PressEnter { .. } if !input.read(cx).is_composing() => {
                        this.save(window, cx)
                    }
                    InputEvent::Change => {
                        this.seed = None;
                        this.candidates.clear();
                        if this.mode == Mode::Existing {
                            this.format =
                                detect(Path::new(input.read(cx).value().as_str()), this.format);
                        }
                        this.error = None;
                        cx.notify();
                    }
                    _ => {}
                },
            )
            .detach();
            cx.subscribe_in(
                &name,
                window,
                |this: &mut Create, input, event, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. })
                        && !input.read(cx).is_composing()
                    {
                        this.path.update(cx, |field, cx| field.focus(window, cx));
                    }
                },
            )
            .detach();
            let markers = MarkerFields::new(editing.as_ref().map(|p| &p.syntax), window, cx);
            Create {
                owner,
                db: self.database.clone(),
                name,
                path,
                format: Format::CslJson,
                mode,
                editing,
                markers,
                impact: None,
                seed: None,
                candidates: Vec::new(),
                busy: false,
                error: None,
            }
        });
        let first = Cell::new(true);
        window.open_dialog(cx, move |dialog, window, cx| {
            if first.replace(false) && form.read(cx).editing.is_none() {
                form.read(cx)
                    .name
                    .clone()
                    .update(cx, |input, cx| input.focus(window, cx));
            }
            let busy = form.read(cx).busy;
            dialog
                .title(label(match form.read(cx).mode {
                    Mode::Manuscript if form.read(cx).editing.is_some() => "project-syntax-title",
                    Mode::New => "project-title",
                    Mode::Existing => "project-existing-title",
                    Mode::Manuscript => "project-word-title",
                }))
                .centered()
                .w(px(610.))
                .overlay_closable(false)
                .on_ok(|_, _, _| false)
                .keyboard(!busy)
                .close_button(!busy)
                .child(form.clone())
        });
    }
}

impl Create {
    fn switch_mode(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.mode == mode || self.path.read(cx).is_composing() {
            return;
        }
        self.seed = None;
        self.candidates.clear();
        self.error = None;
        if self.mode == Mode::Manuscript || mode == Mode::Manuscript {
            self.path.update(cx, |input, cx| {
                input.set_value("", window, cx);
                input.set_placeholder(mode.hint(), window, cx);
            });
        } else {
            self.format = detect(Path::new(self.path.read(cx).value().as_str()), self.format);
        }
        self.mode = mode;
        cx.notify();
    }

    fn select(&mut self, format: Format, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.path.read(cx).is_composing() {
            return;
        }
        let value = self.path.read(cx).value();
        let path = suggest_path(Path::new(value.as_str()), self.format, format);
        if let Some(new) = path.to_str()
            && new != value.as_str()
        {
            self.path
                .update(cx, |field, cx| field.set_value(new.to_owned(), window, cx));
        }
        self.seed = None;
        self.format = format;
        self.error = None;
        cx.notify();
    }

    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if self.mode != Mode::New {
            let pick = cx.prompt_for_paths(gpui::PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some(
                    label(if self.mode == Mode::Manuscript {
                        "project-word-choose"
                    } else {
                        "project-inspect"
                    })
                    .into(),
                ),
            });
            self.busy = true;
            cx.notify();
            cx.spawn_in(window, async move |view, cx| {
                let result = pick.await;
                // A dismissed dialog cannot accept a file picker result.
                let _ = view.update_in(cx, |this, window, cx| {
                    this.busy = false;
                    match result {
                        Ok(Ok(Some(paths))) => {
                            if let Some(path) = paths.first() {
                                this.set_path(path, window, cx);
                            }
                        }
                        Ok(Ok(None)) => {}
                        _ => this.error = Some("quarto-manual"),
                    }
                    cx.notify();
                });
            })
            .detach();
            return;
        }
        let name = format!("references.{}", self.format.extension());
        let directory = dirs::document_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_default();
        let pick = cx.prompt_for_new_path(&directory, Some(&name));
        self.busy = true;
        cx.notify();
        cx.spawn_in(window, async move |view, cx| {
            let result = pick.await;
            // A dismissed dialog cannot accept a file picker result.
            let _ = view.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(Ok(Some(path))) if path.to_str().is_some() => {
                        this.path.update(cx, |field, cx| {
                            field.set_value(path.display().to_string(), window, cx)
                        });
                        this.error = None;
                    }
                    Ok(Ok(None)) => {}
                    _ => this.error = Some("quarto-manual"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.path.read(cx).is_composing() || self.name.read(cx).is_composing() {
            return;
        }
        if self.mode == Mode::Manuscript && self.markers.composing(cx) {
            return;
        }
        let syntax = self.markers.value(cx);
        if self.mode == Mode::Manuscript && !syntax.valid() {
            return;
        }
        let editing = self.editing.clone();
        let approved = self.impact.take();
        self.busy = true;
        self.error = None;
        cx.notify();
        let name = self.name.read(cx).value();
        let path = PathBuf::from(self.path.read(cx).value().as_str());
        let db = self.db.clone();
        let format = self.format;
        let mode = self.mode;
        let seed = self.seed.clone();
        let job = cx.background_spawn(async move {
            if let Some(p) = editing {
                if syntax != p.syntax {
                    if let Some(review) = approved.filter(|i| i.syntax == syntax) {
                        review
                            .proof
                            .check_current()
                            .map_err(|_| "project-syntax-stale")?;
                    } else {
                        let review = impact::compare(&p.path, &p.syntax, syntax.clone())?;
                        if !review.rows.is_empty() {
                            return Ok(Decision::Impact(review));
                        }
                    }
                }
                return store::set_syntax(&db, &p, syntax).map(Decision::Done);
            }
            if mode == Mode::Manuscript {
                return store::create_manuscript_with(&db, &name, &path, syntax)
                    .map(Decision::Done);
            }
            if mode == Mode::New {
                return store::create(&db, &name, &path, format).map(Decision::Done);
            }
            if let Some(seed) = seed {
                return store::adopt(&db, &name, &path, format, &seed).map(Decision::Done);
            }
            if ["qmd", "yaml", "yml"]
                .iter()
                .any(|s| path.extension().is_some_and(|x| x.eq_ignore_ascii_case(s)))
            {
                return reference_citation::quarto::scan::candidates(&path)
                    .ok()
                    .filter(|paths| !paths.is_empty())
                    .map(Decision::Choose)
                    .ok_or("project-no-candidates");
            }
            store::inspect(&path, format).map(Decision::Confirm)
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = job.await;
            // The registry retains the project even if the app closed while saving.
            let _ = view.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(Decision::Impact(review)) => {
                        this.impact = Some(review);
                        cx.notify();
                    }
                    Ok(Decision::Confirm(seed)) => {
                        this.seed = Some(seed);
                        this.path.update(cx, |input, cx| input.focus(window, cx));
                        cx.notify();
                    }
                    Ok(Decision::Choose(paths)) => {
                        this.candidates = paths;
                        cx.notify();
                    }
                    Ok(Decision::Done(catalog)) => {
                        if let Some(owner) = this.owner.upgrade() {
                            owner.update(cx, |main, cx| {
                                if main.database == this.db {
                                    main.writing.accept(catalog);
                                    main.results.notice = Some(if this.editing.is_some() {
                                        "project-syntax-saved"
                                    } else {
                                        "project-created"
                                    });
                                    cx.notify();
                                }
                            });
                        }
                        window.close_dialog(cx);
                    }
                    Err(key) => {
                        this.seed = None;
                        this.error = Some(key);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
}

impl Render for Create {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut form = v_flex().w_full().gap_2().text_size(px(14.));
        if let Some(p) = &self.editing {
            form = form
                .child(div().truncate().text_color(rgb(ACCENT)).child(format!(
                    "{}    {}",
                    p.name,
                    p.format.label()
                )))
                .child(label("project-syntax-note"));
        } else {
            form = form.child(self.destination(cx));
        }
        if let Some(review) = &self.impact {
            form = form
                .child(div().text_color(rgb(ERROR)).child(format!(
                    "{} {}{}",
                    label("project-syntax-effects"),
                    review.rows.len(),
                    label("project-syntax-sites")
                )))
                .child(
                    div()
                        .id("marker-differences")
                        .h(px(156.))
                        .overflow_y_scroll()
                        .child(
                            v_flex().gap_1().children(
                                review
                                    .rows
                                    .iter()
                                    .map(|change| div().flex_none().child(change.description())),
                            ),
                        ),
                );
        } else if self.mode == Mode::Manuscript {
            form = form.child(self.markers.controls(self.busy, cx));
        }
        let invalid = self.mode == Mode::Manuscript && !self.markers.value(cx).valid();
        form.when_some(self.error, |panel, key| {
            panel.child(div().text_color(rgb(ERROR)).child(label(key)))
        })
        .child(
            h_flex()
                .gap_2()
                .justify_end()
                .child(
                    Button::new("project-create")
                        .primary()
                        .label(label(if self.impact.is_some() {
                            "project-syntax-confirm"
                        } else if self.editing.is_some() {
                            "project-syntax-save"
                        } else if self.mode != Mode::Existing {
                            "project-create"
                        } else if self.seed.is_some() {
                            "project-adopt"
                        } else {
                            "project-inspect"
                        }))
                        .disabled(self.busy || invalid)
                        .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                )
                .child(
                    Button::new("project-cancel")
                        .outline()
                        .label(label("cancel"))
                        .disabled(self.busy)
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                ),
        )
    }
}

impl Create {
    fn destination(&self, cx: &mut Context<Self>) -> gpui::Div {
        let path = self.path.read(cx).value();
        let suggestion = yaml(Path::new(path.as_str()));
        let unavailable = suggestion.is_none();
        let text = suggestion.unwrap_or_else(|| {
            if self.mode == Mode::Existing {
                label("project-existing-button").to_owned()
            } else {
                format!("bibliography: references.{}", self.format.extension())
            }
        });
        v_flex()
            .w_full()
            .gap_2()
            .text_size(px(14.))
            .child(label(match self.mode {
                Mode::Manuscript => "project-word-help",
                Mode::Existing => "project-existing-help",
                Mode::New => "project-help",
            }))
            .child(
                h_flex()
                    .justify_between()
                    .child(label("project-caption"))
                    .child(
                        h_flex().gap_1().children(
                            [
                                (Mode::New, "project-new-file"),
                                (Mode::Existing, "project-existing-button"),
                                (Mode::Manuscript, "project-word-mode"),
                            ]
                            .map(|(mode, key)| {
                                let button = Button::new(key)
                                    .small()
                                    .disabled(self.busy)
                                    .label(label(key))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.switch_mode(mode, window, cx);
                                    }));
                                if self.mode == mode {
                                    button.primary()
                                } else {
                                    button.outline()
                                }
                            }),
                        ),
                    ),
            )
            .child(
                Input::new(&self.name)
                    .aria_label(label("project-caption"))
                    .disabled(self.busy),
            )
            .child(
                h_flex()
                    .justify_between()
                    .child(label(match self.mode {
                        Mode::Manuscript => "project-word-path",
                        Mode::Existing => "project-existing-path",
                        Mode::New => "project-path",
                    }))
                    .when(self.mode == Mode::Manuscript, |row| {
                        row.when_some(
                            store::ProjectFormat::manuscript(Path::new(path.as_str())),
                            |row, format| {
                                row.child(div().text_color(rgb(ACCENT)).child(format.label()))
                            },
                        )
                    }),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.path)
                                .aria_label(label(if self.mode == Mode::Manuscript {
                                    "project-word-path"
                                } else {
                                    "project-path"
                                }))
                                .disabled(self.busy),
                        ),
                    )
                    .child(
                        Button::new("project-browse")
                            .outline()
                            .label(label("quarto-browse"))
                            .disabled(self.busy)
                            .on_click(cx.listener(|this, _, window, cx| this.browse(window, cx))),
                    ),
            )
            .when(self.mode != Mode::Manuscript, |d| {
                d.child(
                    h_flex()
                        .gap_2()
                        .children(
                            [Format::CslJson, Format::BibTex, Format::BibLaTex]
                                .into_iter()
                                .map(|format| {
                                    let button = Button::new(format.label())
                                        .small()
                                        .label(format.label())
                                        .disabled(self.busy)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.select(format, window, cx)
                                        }));
                                    if self.format == format {
                                        button.primary()
                                    } else {
                                        button.outline()
                                    }
                                }),
                        )
                        .when(self.format != Format::CslJson, |row| {
                            row.child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(ACCENT))
                                    .child(label("project-eid-note")),
                            )
                        }),
                )
            })
            .when(!self.candidates.is_empty(), |d| {
                d.child(label("project-candidates")).child(
                    v_flex()
                        .id("candidates")
                        .max_h(px(95.))
                        .overflow_y_scroll()
                        .children(self.candidates.iter().enumerate().map(|(i, path)| {
                            let path = path.clone();
                            Button::new(("bib-candidate", i))
                                .small()
                                .outline()
                                .label(path.display().to_string())
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.set_path(&path, window, cx)
                                }))
                        })),
                )
            })
            .when_some(self.seed.as_ref(), |d, seed| {
                d.child(div().text_color(rgb(ACCENT)).child(format!(
                        "{}{}   {}",
                        seed.keys.len(),
                        label("count"),
                        seed.keys
                            .iter()
                            .take(3)
                            .map(|key| key.chars().take(26).collect::<String>())
                            .collect::<Vec<_>>()
                            .join(", ")
                    )))
            })
            .child(label(match self.mode {
                Mode::Manuscript => "project-word-note",
                Mode::Existing => "project-seed-help",
                Mode::New => "project-yaml-help",
            }))
            .when(self.mode != Mode::Manuscript, |d| {
                d.child(
                    h_flex()
                        .p_2()
                        .bg(rgb(TINT))
                        .gap_2()
                        .rounded_md()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(rgb(ACCENT))
                                .child(text.clone()),
                        )
                        .child(
                            Button::new("project-yaml")
                                .small()
                                .outline()
                                .label(label("project-yaml"))
                                .disabled(unavailable)
                                .on_click(move |_, _, cx| style_clipboard::plain(text.clone(), cx)),
                        ),
                )
            })
    }
}

impl LibraryView {
    pub(super) fn project_label_dialog(
        &self,
        key: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(project) = self.writing.displayed().cloned() else {
            return;
        };
        let owner = cx.entity();
        let input = cx.new(|cx| InputState::new(window, cx));
        if let Some(value) = project.labels.get(&key) {
            input.update(cx, |field, cx| field.set_value(value.clone(), window, cx));
        }
        let first = Cell::new(true);
        window.open_dialog(cx, move |dialog, window, cx| {
            if first.replace(false) {
                input.update(cx, |s, cx| s.focus(window, cx));
            }
            let save = |reset: bool| {
                let project = project.clone();
                let key = key.clone();
                let input = input.clone();
                let owner = owner.clone();
                Button::new(if reset { "label-reset" } else { "label-save" })
                    .when(!reset, |button| button.primary())
                    .label(label(if reset { "project-label-reset" } else { "save" }))
                    .on_click(move |_, window, cx| {
                        if input.read(cx).is_composing() {
                            return;
                        }
                        let value = (!reset).then(|| input.read(cx).value().to_string());
                        if value
                            .as_deref()
                            .is_some_and(|s| !reference_domain::valid_citation_label(s))
                        {
                            window.push_notification(
                                crate::ui::feedback::Toast::warning(label("invalid-key")),
                                cx,
                            );
                            return;
                        }
                        owner.update(cx, |this, cx| {
                            if this.writing.displayed() == Some(&project) {
                                this.action_on_project(
                                    super::panel::Action::Set(store::Setting::Label(
                                        key.clone(),
                                        value,
                                    )),
                                    cx,
                                );
                            } else {
                                this.results.notice = Some("project-changed");
                            }
                            cx.notify();
                        });
                        window.close_dialog(cx);
                    })
            };
            dialog
                .centered()
                .title(label("project-label-edit"))
                .on_ok(|_, _, _| false)
                .child(div().child(key.clone()))
                .child(div().child(label("project-label-hint")))
                .child(Input::new(&input))
                .child(
                    h_flex()
                        .gap_2()
                        .justify_end()
                        .child(save(false))
                        .child(save(true))
                        .child(
                            Button::new("label-cancel")
                                .outline()
                                .label(label("cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        ),
                )
        });
    }
    pub(super) fn locator_dialog(&self, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.results.picks.ids().to_vec();
        if ids.len() != 1 || self.query.in_trash() || !self.results.ready {
            window.push_notification(
                crate::ui::feedback::Toast::warning(label("project-one")),
                cx,
            );
            return;
        }
        let active = self.writing.catalog.active.clone();
        let owner = cx.entity();
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("145 / 145-147 / chap. 3 / sec. 2.1")
        });
        let first = Cell::new(true);
        window.open_dialog(cx, move |dialog, window, cx| {
            if first.replace(false) {
                input.update(cx, |s, cx| s.focus(window, cx));
            }
            let locator = input.clone();
            let owner = owner.clone();
            let active = active.clone();
            let ids = ids.clone();
            dialog
                .centered()
                .title(label("project-locator"))
                .on_ok(|_, _, _| false)
                .child(Input::new(&input))
                .child(
                    h_flex()
                        .gap_2()
                        .justify_end()
                        .child(
                            Button::new("locator-copy")
                                .primary()
                                .label(label("copy-citation"))
                                .on_click(move |_, window, cx| {
                                    let input = locator.read(cx);
                                    if input.is_composing() {
                                        return;
                                    }
                                    let Some(page) = super::page_locator(&input.value()) else {
                                        window.push_notification(
                                            crate::ui::feedback::Toast::warning(label(
                                                "project-invalid-page",
                                            )),
                                            cx,
                                        );
                                        return;
                                    };
                                    owner.update(cx, |this, cx| {
                                        if this.writing.catalog.active == active
                                            && this.results.picks.ids() == ids
                                            && !this.query.in_trash()
                                            && this.results.ready
                                        {
                                            this.copy_at(ids.clone(), Some(page.clone()), cx);
                                        } else {
                                            this.results.notice = Some("project-changed");
                                        }
                                        cx.notify();
                                    });
                                    window.close_dialog(cx);
                                }),
                        )
                        .child(
                            Button::new("locator-cancel")
                                .outline()
                                .label(label("cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        ),
                )
        });
    }
}

enum Decision {
    Impact(impact::Impact),
    Confirm(store::Seed),
    Choose(Vec<PathBuf>),
    Done(store::Catalog),
}

fn detect(path: &Path, format: Format) -> Format {
    match path.extension() {
        Some(ext) if ext.eq_ignore_ascii_case("bib") && format == Format::CslJson => Format::BibTex,
        Some(ext) if ext.eq_ignore_ascii_case("json") => Format::CslJson,
        _ => format,
    }
}

impl Create {
    fn set_path(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(path) = path.to_str() {
            self.seed = None;
            self.error = None;
            self.candidates.clear();
            self.format = detect(Path::new(path), self.format);
            self.path.update(cx, |input, cx| {
                input.set_value(path.to_owned(), window, cx);
                input.focus(window, cx);
            });
        } else {
            self.error = Some("quarto-manual");
        }
        cx.notify();
    }
}

#[cfg(test)]
mod locator_tests {
    use super::super::page_locator;

    #[test]
    fn chapter_or_section_can_be_copied_without_injecting_other_citations() {
        for locator in ["chap. 4", "sec. 2.1"] {
            assert_eq!(page_locator(locator).as_deref(), Some(locator));
        }
        for invalid in ["sec. -1", "sec. 4; B", "chap. 4 | suffix=test", "sec. .."] {
            assert!(page_locator(invalid).is_none());
        }
    }
}
