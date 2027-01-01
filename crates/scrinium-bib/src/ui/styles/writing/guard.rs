//! Interrupt only operations that could discard manuscript edits.
use super::{Active, Catalog, Manager, label, unchanged, write};
use crate::ui::theme::ERROR;
use crate::ui::theme::rgb;
use gpui::{App, Context, Entity, WeakEntity, Window, div, prelude::*, px};
use gpui_kit::component::{
    Disableable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputState},
    v_flex,
};
use std::io;

type Continue = Box<dyn FnOnce(&mut Window, &mut App, Option<Active>)>;

struct Prompt {
    owner: WeakEntity<Manager>,
    next: Option<Continue>,
    name: Entity<InputState>,
    active: Option<Active>,
    busy: bool,
    error: Option<&'static str>,
}

pub(super) fn valid_name(field: &InputState) -> Option<String> {
    let value = field.value();
    let name = value.trim();
    (!field.is_composing()
        && !name.is_empty()
        && !name.contains(char::is_control)
        && name.chars().count() <= 120)
        .then(|| name.to_owned())
}

impl Manager {
    /// Shared by the title-bar close button and the platform close request.
    pub(in crate::ui::styles) fn allow_close(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.busy
            || window.has_active_prompt()
            || window.has_active_dialog(cx)
            || self.locator.read(cx).is_composing()
        {
            return false;
        }
        if !self.dirty() {
            return true;
        }
        let id = cx.entity_id();
        self.protect(window, cx, move |window, cx, _| {
            crate::ui::dock::finish(id, window, cx)
        });
        false
    }

    /// The continuation is consumed only on explicit discard or a verified save.
    pub(in crate::ui::styles) fn protect(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
        next: impl FnOnce(&mut Window, &mut App, Option<Active>) + 'static,
    ) {
        let owner = cx.weak_entity();
        let name = cx.new(|cx| InputState::new(window, cx).placeholder(label("paper-name")));
        let prompt = cx.new(|_| Prompt {
            owner,
            next: Some(Box::new(next)),
            name,
            active: self.runtime.paper.clone(),
            busy: false,
            error: None,
        });
        window.open_dialog(cx, move |dialog, _, cx| {
            let busy = prompt.read(cx).busy;
            dialog
                .title(label("paper-unsaved"))
                .centered()
                .w(px(550.))
                .overlay_closable(false)
                .close_button(!busy)
                .keyboard(!busy)
                .child(prompt.clone())
        });
    }
}

impl Prompt {
    fn fail(&mut self, message: &'static str, cx: &mut Context<Self>) {
        self.busy = false;
        self.error = Some(message);
        cx.notify();
    }

    fn finish(&mut self, saved: Option<Active>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(next) = self.next.take() {
            window.close_dialog(cx);
            next(window, cx, saved);
        }
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let manager = owner.read(cx);
        if manager.busy || manager.plan.is_some() || manager.editor.is_some() {
            return self.fail("paper-no-preview", cx);
        }
        let (name, expected) = if let Some(active) = &self.active {
            (active.name.clone(), Some(active.paper.clone()))
        } else {
            let Some(name) = valid_name(self.name.read(cx)) else {
                return self.fail("paper-invalid-name", cx);
            };
            (name, None)
        };
        let Some(paper) = manager.capture() else {
            return self.fail("paper-limit", cx);
        };
        let Ok(paper) = super::with_identity(paper, expected.as_ref()) else {
            return self.fail("paper-save-error", cx);
        };
        let db = manager.db.clone();
        let works = manager.works.clone();
        self.busy = true;
        self.error = None;
        cx.notify();
        let job = cx.background_spawn(async move {
            // The library selection may have changed before a replacement
            // request. Check the old draft directly, including its style pin.
            let style = Catalog::open(super::super::catalog_dir())
                .and_then(|catalog| catalog.resolve(&paper.style))
                .map_err(|_| "paper-no-style")?;
            if style.revision != paper.revision || !unchanged(&db, &works) {
                return Err("paper-stale");
            }
            write(&db, &name, expected.as_ref(), Some(&paper)).map_err(|e| {
                if e.kind() != io::ErrorKind::AlreadyExists {
                    "paper-save-error"
                } else if expected.is_none() {
                    "paper-name-used"
                } else {
                    "paper-stale"
                }
            })?;
            Ok(Active { name, paper })
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = job.await;
            // Closing the application also drops its continuation.
            let _ = view.update_in(cx, |this, window, cx| {
                let saved = match result {
                    Ok(saved) => saved,
                    Err(e) => return this.fail(e, cx),
                };
                owner.update(cx, |manager, cx| {
                    manager.bind(saved.clone());
                    manager.status = label("paper-saved").into();
                    cx.notify();
                });
                this.finish(Some(saved), window, cx);
            });
        })
        .detach();
    }
}

impl Render for Prompt {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let field = match &self.active {
            Some(active) => div().truncate().child(active.name.clone()),
            None => div().child(Input::new(&self.name).disabled(self.busy)),
        };
        v_flex()
            .gap_3()
            .child(label("paper-unsaved-text"))
            .child(field)
            .when_some(self.error, |body, key| {
                body.child(div().text_color(rgb(ERROR)).child(label(key)))
            })
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("paper-save-continue")
                            .tab_index(1)
                            .primary()
                            .disabled(self.busy)
                            .label(label("paper-save-continue"))
                            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                    )
                    .child(
                        Button::new("paper-discard")
                            .tab_index(2)
                            .label(label("paper-discard"))
                            .disabled(self.busy)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.finish(None, window, cx)),
                            ),
                    )
                    .child(
                        Button::new("paper-stay")
                            .label(label("paper-back"))
                            .disabled(self.busy)
                            .on_click(cx.listener(|_, _, window, cx| window.close_dialog(cx))),
                    ),
            )
    }
}
