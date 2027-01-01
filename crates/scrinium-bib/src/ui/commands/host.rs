//! Invoke the same application methods for menu picks and keyboard gestures.
use super::{Action, Hit, Keymap, dialog};
use crate::ui::{
    LibraryView, ReferenceId, config, files, imports, label, licenses, selection, unsaved,
};
use gpui::{Context, FocusHandle, KeyDownEvent, Keystroke, Task, Window};
use gpui_kit::component::WindowExt as _;
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(3);

struct Pending {
    first: String,
    focus: Option<FocusHandle>,
    started: Instant,
    _timeout: Task<()>,
    _blur: Option<gpui::Subscription>,
}

pub(crate) struct Shortcuts {
    pub(crate) keys: Keymap,
    pending: Option<Pending>,
}

pub(super) fn stroke(key: &Keystroke) -> String {
    let m = key.modifiers;
    if m.platform || !key.key.is_ascii() {
        return String::new();
    }
    let mut text = String::new();
    if m.control {
        text.push_str("Ctrl+");
    }
    if m.alt {
        text.push_str("Alt+");
    }
    if m.shift {
        text.push_str("Shift+");
    }
    text.push_str(&key.key.to_ascii_uppercase());
    text
}

impl Shortcuts {
    pub(crate) fn load(window: &mut Window, cx: &mut Context<LibraryView>) -> Self {
        cx.observe_window_activation(window, |view, _, cx| view.cancel_chord(cx))
            .detach();
        let keys = config::shortcuts::load().unwrap_or_else(|_| {
            // The component root becomes available after the view is constructed.
            window.on_next_frame(|window, cx| {
                window.push_notification(
                    crate::ui::feedback::Toast::warning(label("cmd-read-failed")),
                    cx,
                );
            });
            Keymap::default()
        });
        Self {
            keys,
            pending: None,
        }
    }

    pub(crate) fn waiting(&self) -> Option<String> {
        self.pending
            .as_ref()
            .map(|p| format!("{}  {}", p.first, label("cmd-waiting")))
    }

    pub(crate) fn hint(&self, name: &'static str, action: Action) -> String {
        let key = self.keys.get(action);
        if key.is_empty() {
            label(name).to_owned()
        } else {
            format!("{}  {key}", label(name))
        }
    }
}

impl LibraryView {
    pub(crate) fn cancel_chord(&mut self, cx: &mut Context<Self>) {
        if self.shortcuts.pending.take().is_some() {
            cx.notify();
        }
    }

    pub(crate) fn mapped_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = &event.keystroke;
        if event.is_held || key.is_modifier_key() {
            return self.shortcuts.pending.is_some() && event.is_held;
        }
        let pending = self.shortcuts.pending.take();
        if pending.is_some() {
            cx.notify();
        }
        let pending =
            pending.filter(|p| p.started.elapsed() < WAIT && p.focus == window.focused(cx));
        if pending.is_none() && self.copy_preview_selection(event, window, cx) {
            return true;
        }
        let next = stroke(key);
        let prefix = pending.as_ref().map_or("", |p| p.first.as_str());
        match self
            .shortcuts
            .keys
            .resolve(prefix, &next, self.list_focus.is_focused(window))
        {
            Hit::Prefix => {
                let timer = cx.background_executor().timer(WAIT);
                let focus = window.focused(cx);
                let blur = focus
                    .as_ref()
                    .map(|handle| cx.on_blur(handle, window, |view, _, cx| view.cancel_chord(cx)));
                self.shortcuts.pending = Some(Pending {
                    first: next,
                    focus,
                    _blur: blur,
                    started: Instant::now(),
                    _timeout: cx.spawn(async move |this, cx| {
                        timer.await;
                        let _ = this.update(cx, |view, cx| view.cancel_chord(cx));
                    }),
                });
                cx.notify();
            }
            Hit::Run(action) => {
                self.execute(action, window, cx);
            }
            Hit::None => return pending.is_some(),
        }
        true
    }

    fn edit_target(&self) -> Option<ReferenceId> {
        let page = self.results.current()?;
        let visible = page.ids.get(page.visible.clone())?;
        selection::edit_target(self.selected, page.total(), visible.iter().copied())
    }

    pub(super) fn command_enabled(&self, action: Action, window: &Window) -> bool {
        use super::Action::*;
        let ready = !self.unavailable && !self.editor.saving;
        let editable = ready
            && !self.query.in_trash()
            && !self.classification.busy()
            && !(self.classification.form.is_some() && self.sidebar_visible(window));
        match action {
            New => editable && self.editing.is_none(),
            Save => {
                editable
                    && self.inspector.edit_visible(
                        !self.inspector_visible(window),
                        self.narrow(window),
                        self.show_editor,
                    )
            }
            Edit => editable && !self.inspector.editing() && self.edit_target().is_some(),
            Files => {
                ready
                    && !self.query.in_trash()
                    && self.results.ready
                    && !self.results.ids.is_empty()
            }
            Cite | Keys => {
                ready
                    && !self.query.in_trash()
                    && self.results.ready
                    && !self.results.picks.ids().is_empty()
            }
            Project | Existing | Manuscript | InspectCitations | Preflight => {
                self.opened && ready && !self.writing.busy()
            }
            Duplicates => ready && !self.classification.busy(),
            Index => self.can_verify_index(),
            Import | Find | Advanced | Sort => ready,
            Lists => ready && !self.query.in_trash(),
            Library => !self.editor.saving,
            Palette | Help | Bindings | Settings | Backup | Styles | Licenses | Preview => true,
        }
    }

    pub(crate) fn reveal_search_results(&mut self, window: &Window, cx: &mut Context<Self>) {
        crate::ui::dock::activate(cx.entity_id(), cx);
        if self.narrow(window) {
            self.show_editor = false;
            self.layout.show_list();
        }
    }

    pub(crate) fn execute(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        use super::Action::*;
        self.cancel_chord(cx);
        if window.has_active_dialog(cx) || window.has_active_prompt() {
            return;
        }
        self.feedback = None;
        self.results.notice = None;
        if !self.command_enabled(action, window) {
            self.results.notice = Some("feedback-unavailable");
            cx.notify();
            return;
        }
        // A palette opened from the global toolbar can target a hidden list.
        if matches!(action, Sort | New | Edit | Save) {
            crate::ui::dock::activate(cx.entity_id(), cx);
        }
        match action {
            Find => {
                self.reveal_search_results(window, cx);
                self.search.update(cx, |field, cx| {
                    field.focus(window, cx);
                    field.select_all(window, cx);
                });
                cx.notify();
            }
            Advanced => self.open_search(window, cx),
            Sort => self.sort_by(reference_application::SearchSort::Registration, cx),
            New => self.new_registration(window, cx),
            Files => self.open_files(cx),
            Edit => {
                if let Some(id) = self.edit_target() {
                    self.begin_edit(id, window, cx);
                }
            }
            Save => {
                self.save(cx);
                if !self.editor.saving {
                    self.results.notice = Some(if self.editor.composing(cx) {
                        "feedback-save-blocked"
                    } else {
                        self.editor.message.unwrap_or("failed")
                    });
                }
            }
            Keys | Cite => self.copy_keys(action == Cite, cx),
            Project | Existing => self.start_project(action == Existing, window, cx),
            Manuscript => self.create_manuscript_project(window, cx),
            Preview => self.open_word_manuscript(cx),
            Preflight => self.check_submission(window, cx),
            InspectCitations => self.audit_active(window, cx),
            Lists => self.open_citation_lists(window, cx),
            Import => imports::open_import(self.database.clone(), window, cx),
            Settings => self.open_settings(window, cx),
            Backup => files::open_backup(self.database.clone(), cx),
            Styles => self.open_style_manager(window, cx),
            Duplicates => self.open_duplicates(window, cx),
            Index => self.verify_index(window, cx),
            Library => self.request_leave(unsaved::Leave::Switch, window, cx),
            Licenses => licenses::open(window, cx),
            Help => crate::ui::view::shortcuts::open(self, window, cx),
            Palette | Bindings => dialog::open(self, action == Bindings, window, cx),
        }
        self.dispatched(action, window.has_active_dialog(cx), cx);
    }
}
