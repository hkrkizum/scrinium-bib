//! Compare and consolidate two records without loading the entire library.
use crate::theme::rgb;
use crate::{LibraryView, backups, config, imports};
use gpui::{
    Bounds, Context, Div, WeakEntity, Window, WindowBounds, WindowOptions, div, prelude::*, px,
    size,
};
use gpui_kit::component::{
    Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use reference_storage::{
    SqliteStore, StorageError,
    duplicates::{Pair, Scan, Undo},
};
use std::{collections::BTreeSet, path::PathBuf};

fn text(key: &'static str) -> &'static str {
    include_str!("duplicates/ja.tsv")
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .find_map(|(k, v)| (k == key).then_some(v))
        .unwrap_or(key)
}
#[derive(Clone, Copy, PartialEq)]
enum Action {
    Again,
    Next,
    Toggle,
    Exclude,
    Merge,
    Undo,
}

#[derive(Default)]
struct Review {
    scan: Option<Scan>,
    pair: Option<Pair>,
    undo: Option<Undo>,
    keeper: Option<usize>,
    show_all: bool,
    ignored: bool,
}
impl Review {
    fn perform(
        &mut self,
        path: &std::path::Path,
        action: Action,
    ) -> Result<&'static str, StorageError> {
        let mut store = SqliteStore::open_existing(path)?;
        let no_pair = StorageError::InvalidField("no duplicate candidate");
        let mut message = "";
        match action {
            Action::Merge => {
                let pair = self.pair.as_ref().ok_or(no_pair)?;
                let id = pair.works()[self
                    .keeper
                    .ok_or(StorageError::InvalidField("no survivor"))?]
                .id;
                if backups::before_change(path).is_err() {
                    self.keeper = None;
                    return Ok("backup-failed");
                }
                self.undo = Some(store.merge_duplicate(pair, id)?);
                message = "saved";
                self.scan = None;
            }
            Action::Undo => {
                let undo = self.undo.as_ref().ok_or(no_pair)?;
                store.undo_duplicate_merge(undo)?;
                self.undo = None;
                message = "undone";
                self.scan = None;
            }
            Action::Exclude => {
                let id = self.pair.as_ref().ok_or(no_pair)?.signature();
                config::update_library(path, |lib| {
                    if self.ignored {
                        lib.duplicate_exclusions.remove(&id);
                    } else {
                        lib.duplicate_exclusions.insert(id);
                    }
                    Ok(())
                })?;
            }
            Action::Again => self.scan = None,
            Action::Next => {}
            Action::Toggle => {
                self.show_all = !self.show_all;
                self.scan = None;
            }
        }
        self.pair = None;
        self.keeper = None;
        if let Err(err) = self.refresh(path, &mut store) {
            // A committed change must not be reported as failed if only
            // reading the following candidate failed.
            self.scan = None;
            return match action {
                Action::Merge => Ok("saved-rescan"),
                Action::Undo => Ok("undone-rescan"),
                Action::Exclude => Ok("excluded-rescan"),
                _ => Err(err),
            };
        }
        Ok(message)
    }

    fn refresh(
        &mut self,
        path: &std::path::Path,
        store: &mut SqliteStore,
    ) -> Result<(), StorageError> {
        let excluded = config::library(path)?.duplicate_exclusions;
        if self.scan.is_none() {
            self.scan = Some(store.duplicate_scan()?);
        }
        let empty = BTreeSet::new();
        if let Some(scan) = self.scan.as_mut() {
            self.pair = scan.next_pair(store, if self.show_all { &empty } else { &excluded })?;
        }
        self.ignored = self
            .pair
            .as_ref()
            .is_some_and(|p| excluded.contains(&p.signature()));
        Ok(())
    }
}
struct Dialog {
    db: PathBuf,
    owner: WeakEntity<LibraryView>,
    state: Option<Review>,
    message: &'static str,
}
impl LibraryView {
    pub(super) fn open_duplicates(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let owner = cx.weak_entity();
        let db = self.database.clone();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1020.), px(690.)),
                cx,
            ))),
            window_min_size: Some(size(px(770.), px(510.))),
            ..crate::window_options()
        };
        let task = gpui_kit::open_window(options, cx, move |window, cx| {
            window.set_window_title(text("title"));
            cx.new(|cx: &mut Context<Dialog>| {
                let closing = cx.entity();
                window.on_window_should_close(cx, move |_, cx| closing.read(cx).state.is_some());
                crate::dismiss::on_escape(window, cx, |this, window, _| {
                    if this.state.is_some() {
                        window.remove_window();
                    }
                });
                let mut dialog = Dialog {
                    db,
                    owner,
                    state: Some(Review::default()),
                    message: "",
                };
                dialog.start(Action::Again, cx);
                dialog
            })
        });
        cx.spawn(async move |_, _| {
            if task.await.is_err() {
                eprintln!("Duplicate review window unavailable.");
            }
        })
        .detach();
    }
}

impl Dialog {
    fn start(&mut self, action: Action, cx: &mut Context<Self>) {
        let writing = matches!(action, Action::Merge | Action::Undo);
        if writing
            && !self
                .owner
                .upgrade()
                .is_some_and(|view| view.read(cx).can_switch(cx))
        {
            self.message = "draft";
            cx.notify();
            return;
        }
        let Some(mut session) = self.state.take() else {
            return;
        };
        let path = self.db.clone();
        let job = cx.background_spawn(async move {
            let result = session.perform(&path, action);
            (session, result)
        });
        cx.spawn(async move |view, cx| {
            let (mut state, result) = job.await;
            // The user may have exited while the worker was reading.
            let _ = view.update(cx, |this, cx| {
                this.message = result.unwrap_or_else(|_| {
                    state.keeper = None;
                    if writing { "changed" } else { "failure" }
                });
                this.state = Some(state);
                if writing && let Some(owner) = this.owner.upgrade() {
                    owner.update(cx, |main, cx| main.refresh_library(cx));
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn button(&self, key: &'static str, action: Action, cx: &mut Context<Self>) -> Button {
        Button::new(key)
            .label(text(key))
            .small()
            .on_click(cx.listener(move |this, _, _, cx| this.start(action, cx)))
    }
}
fn cell(value: String) -> Div {
    div().flex_1().min_w_0().p_2().child(value)
}
fn comparison(pair: &Pair, keeper: Option<usize>) -> Div {
    let [a, b] = pair.works();
    let counts = pair.counts();
    let evidence = pair.evidence();
    let mut reasons = Vec::new();
    if evidence.doi {
        reasons.push("DOI");
    }
    if evidence.pmid {
        reasons.push("PMID");
    }
    if evidence.title_year {
        reasons.push(text("title-year"));
    }
    let fields = [
        imports::fields(&a.bibliography),
        imports::fields(&b.bibliography),
    ];
    let preview = keeper
        .and_then(|i| pair.combined(pair.works()[i].id))
        .map(|b| imports::fields(&b));
    let names = fields
        .iter()
        .flat_map(|m| m.keys())
        .collect::<BTreeSet<_>>();
    let header = h_flex()
        .bg(rgb(0xe8f1f7))
        .child(div().w(px(132.)).p_2().child(text("field")))
        .children(
            pair.works()
                .iter()
                .zip(counts)
                .map(|(work, (labels, files))| {
                    cell(format!(
                        "{}   {} {}   {} {}",
                        work.citation_key.as_str(),
                        text("classification"),
                        labels,
                        text("attachment"),
                        files
                    ))
                }),
        )
        .when(preview.is_some(), |bar| {
            bar.child(cell(text("preview").to_owned()))
        });
    let mut result = v_flex()
        .gap_1()
        .child(format!("{}   {}", text("match"), reasons.join(" / ")))
        .when(evidence.conflict, |panel| {
            panel.child(div().text_color(rgb(0xa13b21)).child(text("conflict")))
        })
        .child(header);
    let mut names = names.into_iter().collect::<Vec<_>>();
    names.sort_by_key(|k| {
        (
            *k != crate::label("title"),
            fields[0].get(*k) == fields[1].get(*k),
        )
    });
    for name in names {
        let different = fields[0].get(name) != fields[1].get(name);
        let mut row = h_flex()
            .items_start()
            .border_b_1()
            .border_color(rgb(0xe5e9ed))
            .when(different, |r| r.bg(rgb(0xfff7e6)))
            .child(div().w(px(132.)).p_2().child(name.clone()));
        for values in fields.iter().chain(preview.iter()) {
            let value = values.get(name).cloned().unwrap_or_default();
            row = row.child(cell(value));
        }
        result = result.child(row);
    }
    result
}

impl Render for Dialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = v_flex()
            .size_full()
            .p_3()
            .gap_2()
            .bg(rgb(0xffffff))
            .text_color(rgb(0x24394a))
            .text_sm();
        let Some(state) = &self.state else {
            return panel.child(text("busy"));
        };
        let mut bar = h_flex()
            .gap_2()
            .child(self.button("again", Action::Again, cx))
            .child(self.button(
                if state.show_all { "hide" } else { "show" },
                Action::Toggle,
                cx,
            ));
        if state.undo.is_some() {
            bar = bar.child(self.button("undo", Action::Undo, cx));
        }
        let mut panel = panel.child(bar);
        if !self.message.is_empty() {
            panel = panel.child(div().text_color(rgb(0x97511e)).child(text(self.message)));
        }
        if state.undo.is_some() {
            panel = panel.child(text("undo-hint"));
        }
        let Some(pair) = &state.pair else {
            return panel.when(state.scan.is_some(), |p| p.child(text("empty")));
        };
        let mut actions = h_flex().gap_2();
        if let Some(index) = state.keeper {
            actions = actions
                .child(div().flex_1().min_w_0().truncate().child(format!(
                    "{}   {}",
                    text("keep"),
                    pair.works()[index].citation_key.as_str()
                )))
                .child(self.button("confirm", Action::Merge, cx).primary())
                .child(
                    Button::new("back")
                        .small()
                        .label(text("back"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(s) = &mut this.state {
                                s.keeper = None;
                            }
                            cx.notify();
                        })),
                );
            panel = panel.child(text("effect"));
        } else {
            for (i, key) in ["left", "right"].into_iter().enumerate() {
                actions = actions.child(
                    Button::new(key)
                        .label(text(key))
                        .small()
                        .disabled(pair.evidence().conflict || state.ignored)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(s) = &mut this.state {
                                s.keeper = Some(i);
                            }
                            cx.notify();
                        })),
                );
            }
            actions = actions
                .child(self.button(
                    if state.ignored { "restore" } else { "ignore" },
                    Action::Exclude,
                    cx,
                ))
                .child(self.button("next", Action::Next, cx));
        }
        panel.child(actions).child(
            div()
                .id("duplicate-fields")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(comparison(pair, state.keeper)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reference_application::ReferenceStore;
    use reference_domain::{Bibliography, CitationKey, ReferenceKind};

    #[test]
    fn duplicate_undo_is_reported_as_committed_if_the_next_scan_fails()
    -> Result<(), Box<dyn std::error::Error>> {
        let tmp = tempfile::tempdir()?;
        let path = tmp.path().join("library.sqlite3");
        let mut store = SqliteStore::open(&path)?;
        let work = Bibliography {
            kind: ReferenceKind::JournalArticle,
            title: "Synthetic paper".into(),
            authors: vec![],
            year: Some(2024),
            container_title: None,
            doi: None,
            pmid: None,
            abstract_text: None,
            metadata: vec![],
        };
        for key in ["one", "two"] {
            store.insert(&CitationKey::new(key).ok_or("invalid key")?, &work)?;
        }
        let mut state = Review::default();
        state.perform(&path, Action::Again)?;
        state.perform(&path, Action::Exclude)?;
        assert!(state.pair.is_none());
        state.perform(&path, Action::Toggle)?;
        assert!(state.ignored);
        state.perform(&path, Action::Exclude)?;
        state.perform(&path, Action::Again)?;
        assert!(!state.ignored);
        let pair = state.pair.as_ref().ok_or("no candidate")?;
        state.undo = Some(store.merge_duplicate(pair, pair.works()[0].id)?);
        std::fs::write(config::library_path(&path), "broken toml")?;
        assert_eq!(state.perform(&path, Action::Undo)?, "undone-rescan");
        assert!(state.undo.is_none() && state.pair.is_none());
        assert_eq!(store.list()?.len(), 2);
        Ok(())
    }
}
