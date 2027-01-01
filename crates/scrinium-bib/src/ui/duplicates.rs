//! Compare and consolidate two records without loading the entire library.
use crate::services::operations::duplicates::{Action, Impact, Pair, Review, StorageError};
use crate::ui::theme::rgb;
use crate::ui::{LibraryView, imports};
use gpui::{
    AnyWindowHandle, Bounds, Context, Div, WeakEntity, Window, WindowBounds, WindowOptions, div,
    prelude::*, px, size,
};
use gpui_kit::component::{
    Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use std::{collections::BTreeSet, path::PathBuf};

fn text(key: &'static str) -> &'static str {
    crate::i18n::duplicates(key).unwrap_or(key)
}
impl Impact {
    fn summary(&self) -> String {
        let number =
            |n: Option<usize>| n.map_or_else(|| text("unknown").to_owned(), |n| n.to_string());
        format!(
            "{} {}   {} {}   {} {}",
            text("projects"),
            number(self.projects.as_ref().map(Vec::len)),
            text("lists"),
            self.lists.len(),
            text("exports"),
            number(self.exports)
        )
    }
}

struct Dialog {
    db: PathBuf,
    owner: WeakEntity<LibraryView>,
    main: AnyWindowHandle,
    state: Option<Review>,
    message: &'static str,
}
impl LibraryView {
    pub(super) fn open_duplicates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let owner = cx.weak_entity();
        let main = window.window_handle();
        let db = self.database.clone();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1020.), px(690.)),
                cx,
            ))),
            window_min_size: Some(size(px(770.), px(510.))),
            ..crate::ui::window_options()
        };
        let task = crate::ui::dock::open_form(options, text("title"), cx, move |window, cx| {
            cx.new(|cx: &mut Context<Dialog>| {
                let closing = cx.entity();
                crate::ui::dock::guard(cx, move |_, cx| closing.read(cx).state.is_some());
                crate::ui::dismiss::on_escape(window, cx, |this, window, cx| {
                    if this.state.is_some() {
                        crate::ui::dock::close(window, cx);
                    }
                });
                let mut dialog = Dialog {
                    db,
                    owner,
                    main,
                    state: Some(Review::default()),
                    message: "",
                };
                dialog.start(Action::Again, cx);
                dialog
            })
        });
        crate::ui::feedback::observe_window(
            cx.weak_entity(),
            crate::policy::keymap::Action::Duplicates,
            task,
            cx,
        );
    }
}

impl Dialog {
    fn repair(&mut self, name: &str, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let owner = self.owner.clone();
        let path = &self.db;
        let open = |window: &mut Window, cx: &mut gpui::App| {
            owner
                .update(cx, |library, cx| {
                    library.open_merge_repair(path, name, key, window, cx)
                })
                .unwrap_or(false)
        };
        let opened = if crate::ui::dock::is_main(window, cx) {
            open(window, cx)
        } else {
            self.main
                .update(cx, |_, w, cx| open(w, cx))
                .unwrap_or(false)
        };
        if !opened {
            self.message = "repair-unavailable";
            cx.notify();
        }
    }

    fn start(&mut self, action: Action, cx: &mut Context<Self>) {
        let writing = matches!(
            action,
            Action::Merge | Action::Undo | Action::ApproveAccession
        );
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
        let accession_id = session
            .accession
            .as_ref()
            .filter(|_| action == Action::ApproveAccession)
            .map(|candidate| candidate.reference().id);
        let path = self.db.clone();
        let job = cx.background_spawn(async move {
            let result = session.perform(&path, action);
            (session, result)
        });
        cx.spawn(async move |view, cx| {
            let (mut state, result) = job.await;
            let committed = state.committed;
            let edited = accession_id.filter(|_| committed);
            // The user may have exited while the worker was reading.
            let _ = view.update(cx, |this, cx| {
                this.message = result.unwrap_or_else(|error| {
                    state.keeper = None;
                    if matches!(error, StorageError::ResearchMembership) {
                        "enrolled"
                    } else if writing {
                        "changed"
                    } else {
                        "failure"
                    }
                });
                this.state = Some(state);
                if committed && let Some(owner) = this.owner.upgrade() {
                    owner.update(cx, |main, cx| {
                        if let Some(id) = edited {
                            main.project_edited(id, cx);
                        }
                        main.refresh_library(cx);
                    });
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
fn comparison(pair: &Pair, keeper: Option<usize>, impact: &[Impact; 2]) -> Div {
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
        .children(pair.works().iter().zip(counts).zip(impact).map(
            |((work, (labels, files)), usage)| {
                cell(format!(
                    "{}   {} {}   {} {}\n{}",
                    work.citation_key.as_str(),
                    text("classification"),
                    labels,
                    text("attachment"),
                    files,
                    usage.summary()
                ))
            },
        ))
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
            *k != crate::ui::label("title"),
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
            .flex_wrap()
            .child(self.button("again", Action::Again, cx))
            .child(self.button(
                if state.identifiers {
                    "include-titles"
                } else {
                    "identifiers"
                },
                Action::Identifiers,
                cx,
            ))
            .child(self.button("history", Action::History, cx))
            .child(self.button("accessions", Action::Accessions, cx))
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
        if !state.repairs.is_empty() {
            panel = panel.child(
                v_flex()
                    .id("project-repairs")
                    .max_h(px(98.))
                    .overflow_y_scroll()
                    .gap_1()
                    .child(text("repair-help"))
                    .children(state.repairs.iter().enumerate().map(|(i, (name, key))| {
                        let name = name.clone();
                        let key = key.clone();
                        Button::new(("repair-merge", i))
                            .small()
                            .outline()
                            .label(format!("{}   {name}   {key}", text("repair")))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.repair(&name, &key, window, cx)
                            }))
                    })),
            );
        }
        if state.accessions {
            let Some(candidate) = state.accession.as_ref() else {
                return panel.child(text("accession-empty"));
            };
            let work = candidate.reference();
            return panel
                .child(text("accession-info"))
                .child(div().truncate().child(format!(
                    "{}    {}",
                    work.citation_key.as_str(),
                    work.bibliography.title
                )))
                .child(format!(
                    "EndNote    {}    ->    PMID    {}",
                    candidate.raw(),
                    candidate.pmid()
                ))
                .when(candidate.duplicate(), |v| {
                    v.child(
                        div()
                            .text_color(rgb(0xa13b21))
                            .child(text("accession-duplicate")),
                    )
                })
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            self.button("accession-apply", Action::ApproveAccession, cx)
                                .primary(),
                        )
                        .child(self.button("accession-next", Action::SkipAccession, cx)),
                );
        }
        if let Some(events) = &state.history {
            return panel.child(text("history-hint")).child(
                div()
                    .id("merge-events")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .when(events.is_empty(), |v| v.child(text("history-empty")))
                    .children(events.iter().map(|entry| {
                        let status = if entry.undone {
                            "history-undone"
                        } else if entry.active {
                            "history-active"
                        } else {
                            "history-ended"
                        };
                        div()
                            .p_2()
                            .border_b_1()
                            .border_color(rgb(0xe5e9ed))
                            .child(format!(
                                "{} UTC   {}  ->  {}    {} {}    {}",
                                entry.created,
                                entry.donor_key,
                                entry.survivor_key,
                                text("attachment"),
                                entry.attached,
                                text(status)
                            ))
                    })),
            );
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
            let source = &state.impact[1 - index];
            panel = panel
                .child(text("effect"))
                .child(div().truncate().child(format!(
                    "{}   {}    {}",
                    text("impact"),
                    source.summary(),
                    source
                        .projects
                        .iter()
                        .flatten()
                        .map(|(name, key)| format!("{name} ({key})"))
                        .chain(source.lists.iter().cloned())
                        .collect::<Vec<_>>()
                        .join(", ")
                )));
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
            if let Some(scan) = &state.scan {
                actions = actions.child(self.button("defer", Action::Defer, cx).label(format!(
                    "{} ({})",
                    text("defer"),
                    scan.group_len()
                )));
            }
        }
        panel.child(actions).child(
            div()
                .id("duplicate-fields")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(comparison(pair, state.keeper, &state.impact)),
        )
    }
}
