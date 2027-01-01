//! Compare and consolidate two records without loading the entire library.
use crate::ui::theme::rgb;
use crate::ui::{LibraryView, backups, config, imports};
use gpui::{
    AnyWindowHandle, Bounds, Context, Div, WeakEntity, Window, WindowBounds, WindowOptions, div,
    prelude::*, px, size,
};
use gpui_kit::component::{
    Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use reference_storage::{
    SqliteStore, StorageError,
    duplicates::{Merge, Pair, Scan, Undo},
    transfer,
};
use std::{collections::BTreeSet, path::PathBuf};

fn text(key: &'static str) -> &'static str {
    crate::i18n::duplicates(key).unwrap_or(key)
}
#[derive(Clone, Copy, PartialEq)]
enum Action {
    Again,
    History,
    Identifiers,
    Accessions,
    SkipAccession,
    ApproveAccession,
    Defer,
    Next,
    Toggle,
    Exclude,
    Merge,
    Undo,
}

#[derive(Clone, Default, Eq, PartialEq)]
struct Impact {
    projects: Option<Vec<(String, String)>>,
    lists: Vec<String>,
    exports: Option<usize>,
}

fn impact(path: &std::path::Path, pair: &Pair) -> Result<[Impact; 2], StorageError> {
    let catalog = crate::services::publishing::projects::load(path).ok();
    let lists = config::library(path)?.papers;
    let links = crate::services::publishing::tracked_uses(path, pair.works());
    Ok(std::array::from_fn(|index| {
        let id = pair.works()[index].id;
        Impact {
            projects: catalog.as_ref().map(|items| {
                items
                    .projects
                    .iter()
                    .flat_map(|p| {
                        p.ids
                            .iter()
                            .zip(&p.keys)
                            .filter(move |(member, _)| **member == id)
                            .map(|(_, key)| (p.name.clone(), key.clone()))
                    })
                    .collect()
            }),
            lists: lists
                .iter()
                .filter(|(_, p)| p.entries.iter().any(|e| e.id == id.0))
                .map(|(name, _)| name.clone())
                .collect(),
            exports: links.map(|counts| counts[index]),
        }
    }))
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

#[derive(Default)]
struct Review {
    scan: Option<Scan>,
    pair: Option<Pair>,
    undo: Option<Undo>,
    keeper: Option<usize>,
    show_all: bool,
    ignored: bool,
    identifiers: bool,
    accessions: bool,
    accession: Option<transfer::Accession>,
    history: Option<Vec<Merge>>,
    impact: [Impact; 2],
    repairs: Vec<(String, String)>,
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
        self.history = None;
        self.accessions = matches!(
            action,
            Action::Accessions | Action::ApproveAccession | Action::SkipAccession
        );
        match action {
            Action::Accessions | Action::ApproveAccession | Action::SkipAccession => {
                self.keeper = None;
                self.pair = None;
                self.scan = None;
                let after = if action == Action::Accessions {
                    None
                } else {
                    let candidate = self.accession.as_ref().ok_or(no_pair)?;
                    if action == Action::ApproveAccession {
                        candidate.approve(path)?;
                        message = "accession-saved";
                    }
                    Some(candidate.reference().id)
                };
                self.accession = None;
                self.accession = match transfer::next_accession(path, after) {
                    Ok(next) => next,
                    Err(_) if action == Action::ApproveAccession => {
                        return Ok("accession-saved-error");
                    }
                    Err(error) => return Err(error),
                };
                return Ok(message);
            }
            Action::History => {
                self.history = Some(store.duplicate_history()?);
                self.keeper = None;
                return Ok("");
            }
            Action::Identifiers => {
                self.identifiers = !self.identifiers;
                self.scan = None;
            }
            Action::Defer => self.scan.as_mut().ok_or(no_pair)?.defer_group(),
            Action::Merge => {
                let pair = self.pair.as_ref().ok_or(no_pair)?;
                let keeper = self
                    .keeper
                    .ok_or(StorageError::InvalidField("no survivor"))?;
                let id = pair.works()[keeper].id;
                if backups::before_change(path).is_err() {
                    self.keeper = None;
                    return Ok("backup-failed");
                }
                if impact(path, pair)? != self.impact {
                    self.scan = None;
                    self.pair = None;
                    self.keeper = None;
                    return Ok("impact-changed");
                }
                self.undo = Some(store.merge_duplicate(pair, id)?);
                self.repairs = self.impact[1 - keeper].projects.clone().unwrap_or_default();
                message = "saved";
                self.scan = None;
            }
            Action::Undo => {
                let undo = self.undo.as_ref().ok_or(no_pair)?;
                store.undo_duplicate_merge(undo)?;
                self.undo = None;
                self.repairs.clear();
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
            self.scan = Some(if self.identifiers {
                store.duplicate_identifiers()?
            } else {
                store.duplicate_scan()?
            });
        }
        let empty = BTreeSet::new();
        if let Some(scan) = self.scan.as_mut() {
            self.pair = scan.next_pair(store, if self.show_all { &empty } else { &excluded })?;
        }
        if let Some(pair) = self.pair.take() {
            self.impact = impact(path, &pair)?;
            self.pair = Some(pair);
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
            let edited = accession_id.filter(|_| result.is_ok());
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
                if writing && let Some(owner) = this.owner.upgrade() {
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

#[cfg(test)]
mod tests {
    use super::*;
    use reference_application::ReferenceStore;
    use reference_domain::{Bibliography, CitationKey, ReferenceKind};

    #[test]
    fn accession_review_excludes_ris_numbers_after_endnote_abstract_updates()
    -> Result<(), Box<dyn std::error::Error>> {
        use reference_import::Format;
        use reference_storage::transfer::{Field, Selection, Selections};

        let dir = tempfile::tempdir()?;
        let db = dir.path().join("library.sqlite3");
        let file = dir.path().join("study");
        let store = SqliteStore::open(&db)?;
        let cancel = std::sync::atomic::AtomicBool::new(false);
        std::fs::write(
            &file,
            "TY  - JOUR\nTI  - Study\nDO  - 10.1000/study\nAN  - 12345\nER  -\n",
        )?;
        let plan = transfer::preview(&db, &file, Format::Ris, "test", None)?;
        transfer::apply(&db, &plan, &[transfer::Action::Insert], &cancel, |_| {})?;
        std::fs::write(
            &file,
            "<record><ref-type>17</ref-type><title>Study</title><doi>10.1000/study</doi><abstract>New</abstract></record>",
        )?;
        let update = transfer::preview(&db, &file, Format::EndNoteXml, "test", None)?;
        transfer::apply_with_fields(
            &db,
            &update,
            &[transfer::Action::Reconcile],
            &Selections::from([(0, Selection::from([Field::Abstract]))]),
            &cancel,
            |_| {},
        )?;
        let mut review = Review::default();
        review.perform(&db, Action::Accessions)?;
        assert!(review.accessions && review.accession.is_none());
        assert!(review.perform(&db, Action::ApproveAccession).is_err());
        let works = store.list()?;
        assert_eq!(works.len(), 1);
        assert_eq!(works[0].bibliography.abstract_text.as_deref(), Some("New"));
        assert_eq!(works[0].bibliography.pmid, None);
        Ok(())
    }

    #[test]
    fn accession_review_is_read_only_until_approved() -> Result<(), Box<dyn std::error::Error>> {
        use reference_application::{EditOutcome, ReferenceEditor};
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("library.sqlite3");
        let file = dir.path().join("paper.xml");
        let mut store = SqliteStore::open(&db)?;
        std::fs::write(
            &file,
            "<record><ref-type>17</ref-type><title>Study</title><accession-num>\u{ff10}123</accession-num></record>",
        )?;
        let plan = transfer::preview(
            &db,
            &file,
            reference_import::Format::EndNoteXml,
            "test",
            None,
        )?;
        transfer::apply(
            &db,
            &plan,
            &[transfer::Action::Insert],
            &std::sync::atomic::AtomicBool::new(false),
            |_| {},
        )?;
        let old = store.list()?.remove(0);
        let mut work = old.bibliography.clone();
        work.pmid = None;
        assert!(matches!(
            store.replace(&old, &work, old.citation_key.label())?,
            EditOutcome::Updated
        ));
        let mut review = Review::default();
        review.perform(&db, Action::Accessions)?;
        assert_eq!(review.accession.as_ref().map(|a| a.pmid()), Some("0123"));
        review.perform(&db, Action::SkipAccession)?;
        assert_eq!(store.list()?[0].bibliography.pmid, None);
        review.perform(&db, Action::Accessions)?;
        review.perform(&db, Action::ApproveAccession)?;
        assert_eq!(store.list()?[0].bibliography.pmid.as_deref(), Some("0123"));
        Ok(())
    }

    #[test]
    fn merge_retains_explicit_project_repair_links_until_undo()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::services::publishing::projects;
        let tmp = tempfile::tempdir()?;
        let path = tmp.path().join("library.sqlite3");
        crate::ui::document_samples::seed(&path)?;
        let mut store = SqliteStore::open_existing(&path)?;
        let work = store.list()?.remove(0);
        let donor = store.insert(
            &CitationKey::new("alias").ok_or("invalid key")?,
            &work.bibliography,
        )?;
        let donor = donor.ok_or("missing donor")?;
        let target = tmp.path().join("paper.json");
        projects::create(
            &path,
            "Paper",
            &target,
            reference_citation::quarto::Format::CslJson,
        )?;
        let published = projects::publish(&path, "Paper", &[donor])?;
        let key = published.catalog.projects[0].keys[0].clone();
        assert!(reference_domain::citation_token(&key).is_some());
        let original = std::fs::read(&target)?;
        let mut review = Review::default();
        review.perform(&path, Action::Again)?;
        let pair = review.pair.as_ref().ok_or("missing pair")?;
        review.keeper = pair.works().iter().position(|r| r.id == work.id);
        assert_eq!(review.perform(&path, Action::Merge)?, "saved");
        assert_eq!(review.repairs, [("Paper".into(), key)]);
        assert_eq!(std::fs::read(&target)?, original);
        review.perform(&path, Action::Undo)?;
        assert!(review.repairs.is_empty());
        Ok(())
    }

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
        assert!(state.pair.is_some());
        state.perform(&path, Action::Identifiers)?;
        assert!(state.pair.is_none());
        state.perform(&path, Action::Identifiers)?;
        state.perform(&path, Action::Defer)?;
        assert!(state.pair.is_none());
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
        state.perform(&path, Action::History)?;
        assert_eq!(state.history.as_ref().map(Vec::len), Some(1));
        state.perform(&path, Action::Again)?;
        assert!(state.history.is_none());
        std::fs::write(config::library_path(&path), "broken toml")?;
        assert_eq!(state.perform(&path, Action::Undo)?, "undone-rescan");
        assert!(state.undo.is_none() && state.pair.is_none());
        assert_eq!(store.list()?.len(), 2);
        Ok(())
    }
}
