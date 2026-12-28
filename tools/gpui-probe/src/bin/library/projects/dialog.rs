//! Opt in to a single new bibliography. Never edit the manuscript or its YAML.
use super::{
    Format, LibraryView, Path, PathBuf, label, store, style_clipboard, suggest_path, yaml,
};
use crate::{
    theme::rgb,
    view::{ACCENT, ERROR, TINT},
};
use gpui::{Context, Entity, WeakEntity, Window, div, prelude::*, px};
use gpui_kit::component::{
    Disableable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    v_flex,
};
use std::cell::Cell;

struct Create {
    owner: WeakEntity<LibraryView>,
    db: PathBuf,
    name: Entity<InputState>,
    path: Entity<InputState>,
    format: Format,
    busy: bool,
    error: Option<&'static str>,
}

impl LibraryView {
    pub(crate) fn create_project(&self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.opened || self.unavailable || self.writing.busy() || window.has_active_dialog(cx) {
            return;
        }
        let name = cx.new(|cx| InputState::new(window, cx).placeholder(label("project-example")));
        let path = cx.new(|cx| InputState::new(window, cx).placeholder(label("project-path-hint")));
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
            Create {
                owner,
                db: self.database.clone(),
                name,
                path,
                format: Format::CslJson,
                busy: false,
                error: None,
            }
        });
        let first = Cell::new(true);
        window.open_dialog(cx, move |dialog, window, cx| {
            if first.replace(false) {
                form.read(cx)
                    .name
                    .clone()
                    .update(cx, |input, cx| input.focus(window, cx));
            }
            let busy = form.read(cx).busy;
            dialog
                .title(label("project-title"))
                .centered()
                .w(px(610.))
                .overlay_closable(false)
                .keyboard(!busy)
                .close_button(!busy)
                .child(form.clone())
        });
    }
}

impl Create {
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
        self.format = format;
        self.error = None;
        cx.notify();
    }

    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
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
        self.busy = true;
        self.error = None;
        cx.notify();
        let name = self.name.read(cx).value();
        let path = PathBuf::from(self.path.read(cx).value().as_str());
        let db = self.db.clone();
        let format = self.format;
        let job = cx.background_spawn(async move { store::create(&db, &name, &path, format) });
        cx.spawn_in(window, async move |view, cx| {
            let result = job.await;
            // The registry retains the project even if the app closed while saving.
            let _ = view.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(catalog) => {
                        if let Some(owner) = this.owner.upgrade() {
                            owner.update(cx, |main, cx| {
                                if main.database == this.db {
                                    main.writing.accept(catalog);
                                    main.results.notice = Some("project-created");
                                    cx.notify();
                                }
                            });
                        }
                        window.close_dialog(cx);
                    }
                    Err(key) => {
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
        let path = self.path.read(cx).value();
        let text = yaml(Path::new(path.as_str()))
            .unwrap_or_else(|| format!("bibliography: references.{}", self.format.extension()));
        v_flex()
            .w_full()
            .gap_2()
            .text_size(px(14.))
            .child(label("project-help"))
            .child(label("project-caption"))
            .child(
                Input::new(&self.name)
                    .aria_label(label("project-caption"))
                    .disabled(self.busy),
            )
            .child(label("project-path"))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.path)
                                .aria_label(label("project-path"))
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
            .child(
                h_flex().gap_2().children(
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
                ),
            )
            .child(label("project-yaml-help"))
            .child(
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
                            .on_click(move |_, _, cx| style_clipboard::plain(text.clone(), cx)),
                    ),
            )
            .when_some(self.error, |panel, key| {
                panel.child(div().text_color(rgb(ERROR)).child(label(key)))
            })
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("project-create")
                            .primary()
                            .label(label("project-create"))
                            .disabled(self.busy)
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

impl LibraryView {
    pub(super) fn locator_dialog(&self, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.results.picks.ids.clone();
        if ids.len() != 1 || self.in_trash() || !self.results.ready {
            window.push_notification(
                gpui_kit::component::notification::Notification::warning(label("project-one")),
                cx,
            );
            return;
        }
        let active = self.writing.catalog.active.clone();
        let owner = cx.entity();
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("145 / 145-147"));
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
                                    let page=locator.read(cx).value().to_string();
                                    if locator.read(cx).is_composing() || super::located("[@key]",&page).is_none(){
                                        window.push_notification(gpui_kit::component::notification::Notification::warning(label("project-invalid-page")),cx);
                                        return;
                                    }
                                    owner.update(cx, |this, cx| {
                                        if this.writing.catalog.active == active
                                            && this.results.picks.ids == ids
                                            && !this.in_trash()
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
