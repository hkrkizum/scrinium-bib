//! Window-local find, citation lookup and navigation after a save.
mod model;
mod view;

use self::model::{Hit, Results};
use super::{Panel, Tray};
use gpui::{App, Context, Entity, Focusable, Keystroke, Task, Window, prelude::*};
use gpui_kit::component::{
    WindowExt as _,
    input::{InputEvent, InputState},
};
use std::sync::Arc;

fn label(key: &'static str) -> &'static str {
    include_str!("find-ja.tsv")
        .lines()
        .filter_map(|row| row.split_once('\t'))
        .find_map(|(id, label)| (id == key).then_some(label))
        .unwrap_or(key)
}

fn shortcut(key: &Keystroke) -> bool {
    let m = key.modifiers;
    key.key == "f" && (m.control || m.platform) && !m.shift && !m.alt
}

pub(super) struct Find {
    pub(super) open: bool,
    input: Entity<InputState>,
    clear_input: bool,
    pending: Option<Task<()>>,
    results: Option<Results>,
    source: Option<Arc<[u64]>>,
    changed: Option<usize>,
    follow: bool,
    unused: Vec<String>,
    show_unused: bool,
}

impl Find {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Panel>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(label("query")));
        cx.subscribe_in(
            &input,
            window,
            |panel, input, event: &InputEvent, window, cx| {
                if !panel.find.open {
                    return;
                }
                match event {
                    InputEvent::Change => panel.clear_find_hits(cx),
                    InputEvent::PressEnter { shift, .. } if !input.read(cx).is_composing() => {
                        panel.visit_match(*shift, window, cx)
                    }
                    _ => {}
                }
            },
        )
        .detach();
        let id = window.window_handle().window_id();
        let weak = cx.weak_entity();
        let keys = App::intercept_keystrokes(cx, move |event, window, cx| {
            if shortcut(&event.keystroke)
                && window.window_handle().window_id() == id
                && !window.has_active_prompt()
                && !window.has_active_dialog(cx)
                && let Some(view) = weak.upgrade()
            {
                view.update(cx, |this, cx| {
                    if this.live.is_some()
                        && !this.locked
                        && !this.find.input.read(cx).is_composing()
                        && !this.path.read(cx).is_composing()
                    {
                        this.open_find(window, cx);
                        cx.stop_propagation();
                    }
                });
            }
        });
        cx.on_release(move |_, _| drop(keys)).detach();
        Self {
            open: false,
            input,
            clear_input: false,
            pending: None,
            results: None,
            source: None,
            changed: None,
            follow: false,
            unused: vec![],
            show_unused: false,
        }
    }

    pub(super) fn reset(&mut self) {
        self.open = false;
        self.clear_input = true;
        self.pending = None;
        self.results = None;
        self.source = None;
        self.changed = None;
        self.follow = false;
        self.unused.clear();
        self.show_unused = false;
    }

    pub(super) fn active(&self) -> Option<Hit> {
        self.results.as_ref()?.active()
    }

    pub(super) fn focused(&self, window: &Window, cx: &App) -> bool {
        self.open && self.input.read(cx).focus_handle(cx).is_focused(window)
    }
}

impl Panel {
    fn clear_find_hits(&mut self, cx: &mut Context<Self>) {
        self.find.pending = None;
        self.find.results = None;
        if let Some(live) = &self.live {
            live.body.update(cx, |reader, cx| reader.set_hit(None, cx));
        }
        cx.notify();
    }

    fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tray = Tray::Closed;
        self.find.open = true;
        let clear = std::mem::take(&mut self.find.clear_input);
        self.find.input.update(cx, |input, cx| {
            if clear {
                input.set_value("", window, cx);
            }
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        cx.notify();
    }

    pub(super) fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.focused(window, cx) {
            window.blur(cx);
        }
        self.find.open = false;
        self.find.show_unused = false;
        self.clear_find_hits(cx);
    }

    pub(super) fn find_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.open_find(window, cx);
        self.find.input.update(cx, |input, cx| {
            input.set_value(format!("@{key}"), window, cx);
            input.select_all(window, cx);
        });
        self.clear_find_hits(cx);
        self.visit_match(false, window, cx);
    }

    fn select_match(&mut self, backwards: bool, window: &mut Window, cx: &mut Context<Self>) {
        let hit = self.find.results.as_mut().and_then(|r| r.step(backwards));
        if let Some(live) = &self.live {
            live.body
                .update(cx, |reader, cx| reader.set_hit(hit.clone(), cx));
        }
        if let Some((paragraph, _)) = hit {
            self.go_to(paragraph, window, cx);
        }
        cx.notify();
    }

    fn visit_match(&mut self, backwards: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.pending.is_some() || self.find.input.read(cx).is_composing() {
            return;
        }
        if self.find.results.is_some() {
            return self.select_match(backwards, window, cx);
        }
        let query = self.find.input.read(cx).value();
        let Some(comparison) = &self.comparison else {
            return;
        };
        if query.trim().is_empty() {
            return;
        }
        let snapshot = comparison.preview.clone();
        let work = cx.background_spawn(async move {
            let reading = snapshot.reading.as_ref()?;
            Some(Results::search(
                reading.body.paragraphs.iter().map(|p| p.text.as_str()),
                &reading.positions,
                &query,
            ))
        });
        // Editing the query, replacing the draft or closing find cancels this task.
        self.find.pending = Some(cx.spawn_in(window, async move |view, cx| {
            let hits = work.await;
            // A closed preview may disappear while searching a large document.
            let _ = view.update_in(cx, |this, window, cx| {
                this.find.pending = None;
                this.find.results = hits;
                this.select_match(backwards, window, cx);
            });
        }));
        cx.notify();
    }

    pub(super) fn reload_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.clear_find_hits(cx);
        let Some(data) = self
            .comparison
            .as_ref()
            .and_then(|c| c.preview.reading.as_ref())
        else {
            return self.find.reset();
        };
        self.find.unused = self
            .observed
            .as_ref()
            .and_then(|stamp| stamp.project.as_ref())
            .map_or_else(Vec::new, |p| model::unused(&p.keys, &data.positions));
        self.find.show_unused &= !self.find.unused.is_empty();
        let previous = self.find.source.replace(data.source.clone());
        if data.source.is_empty() {
            self.find.changed = None;
        } else if let Some(para) = previous.and_then(|old| model::change(&old, &data.source)) {
            self.find.changed = Some(para);
            if self.find.follow && (self.showing_body() || self.showing_pages()) {
                self.go_to(para, window, cx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ctrl_f_does_not_steal_typing_or_another_search_shortcut() {
        let mut key = Keystroke {
            key: "f".into(),
            ..Default::default()
        };
        assert!(!shortcut(&key));
        key.modifiers.control = true;
        assert!(shortcut(&key));
        key.modifiers.shift = true;
        assert!(!shortcut(&key));
        key.modifiers.shift = false;
        key.modifiers.alt = true;
        assert!(!shortcut(&key));
        key.modifiers.alt = false;
        key.key = "g".into();
        assert!(!shortcut(&key));
    }
}
