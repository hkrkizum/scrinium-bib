//! Project-bound citation details. A manuscript cannot select a library or PDF path.
use super::*;
use crate::services::publishing::projects::Project;
use crate::ui::{
    files,
    inspector::author_name,
    theme::{ACCENT, rgb},
};
use gpui::{Div, FontWeight, div};
use gpui_kit::{
    base::SelectableText,
    component::{
        Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex, v_flex,
    },
};
use reference_domain::{Reference, ReferenceId};
use reference_storage::SqliteStore;

type Work = (String, ReferenceId);

fn records(db: &Path, project: &Project, works: &[Work]) -> Option<Vec<Reference>> {
    let identity = SqliteStore::word_identity(db).ok()?;
    if works.is_empty() || project.word_identity.as_ref() != Some(&identity) {
        return None;
    }
    let known = project
        .ids
        .iter()
        .zip(&project.keys)
        .collect::<std::collections::HashSet<_>>();
    if works.iter().any(|(key, id)| !known.contains(&(id, key))) {
        return None;
    }
    let ids = works.iter().map(|(_, id)| *id).collect::<Vec<_>>();
    let found = SqliteStore::read_selection(db, &ids).ok()?;
    for (work, (key, id)) in found.iter().zip(works) {
        if work.id != *id || work.citation_key.publication() != project.source_key(key) {
            return None;
        }
    }
    Some(found)
}

struct Selection {
    target: Target,
    works: Vec<Work>,
}

impl Selection {
    fn read(&self, works: &[Work]) -> Option<Vec<Reference>> {
        records(self.target.database(), &self.target.current().ok()?, works)
    }
}

#[derive(Default)]
enum State {
    #[default]
    Loading,
    Ready(Vec<Reference>),
    Missing,
}

/// A citation drawer is scoped to one document snapshot.
#[derive(Default)]
pub(super) struct Details {
    selection: Option<Arc<Selection>>,
    state: State,
}

impl Details {
    pub(super) fn open(&self) -> bool {
        self.selection.is_some()
    }

    // Even reselecting the same citation starts a fresh generation.
    fn matches(&self, selection: &Arc<Selection>) -> bool {
        self.selection
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, selection))
    }

    /// Load the selected citation cluster off the UI thread.
    pub(super) fn pick(&mut self, target: &Target, works: Vec<Work>, cx: &mut Context<Panel>) {
        let selection = Arc::new(Selection {
            target: target.clone(),
            works,
        });
        self.selection = Some(selection.clone());
        self.state = State::Loading;
        cx.notify();
        let request = selection.clone();
        let task = cx.background_spawn(async move { request.read(&request.works) });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            // Closing the drawer or replacing a document discards this result.
            let _ = view.update(cx, |panel, cx| {
                if panel.details.matches(&selection) {
                    panel.details.state = match result {
                        Some(books) if panel.session.current => State::Ready(books),
                        _ => State::Missing,
                    };
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn open_pdf(&self, index: usize, cx: &mut Context<Panel>) {
        let Some(selection) = self.selection.clone() else {
            return;
        };
        let request = selection.clone();
        let task = cx.background_spawn(async move {
            let work = request.works.get(index)?;
            request.read(std::slice::from_ref(work))?;
            Some((work.1, files::row_pdf(request.target.database(), work.1)))
        });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            // Only the current citation can open a file or its attachment manager.
            let _ = view.update(cx, |panel, cx| {
                if !panel.details.matches(&selection) || !panel.session.current {
                    return;
                }
                match result {
                    Some((_, Some((path, true)))) => cx.open_with_system(&path),
                    Some((_, Some((path, false)))) => crate::ui::viewer::open_pdf(path, cx),
                    Some((id, None)) => {
                        files::open_files(selection.target.database().into(), Some(id), cx)
                    }
                    None => {
                        panel.details.state = State::Missing;
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    /// Keep the close button visible while scrolling through long abstracts.
    pub(super) fn view(&self, cx: &Context<Panel>) -> Option<Div> {
        let selection = self.selection.as_ref()?;
        let header = h_flex()
            .gap_1()
            .flex_shrink_0()
            .child(
                div()
                    .flex_1()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(crate::ui::label("detail")),
            )
            .child(
                Button::new("close-citation")
                    .small()
                    .ghost()
                    .label(label("details-close"))
                    .on_click(cx.listener(|panel, _, _, cx| {
                        panel.details = Self::default();
                        cx.notify();
                    })),
            );
        let pane = v_flex()
            .w(px(300.))
            .h_full()
            .flex_shrink_0()
            .min_h_0()
            .border_l_1()
            .border_color(rgb(0xdce3e8))
            .pl_3()
            .gap_2()
            .text_size(px(14.))
            .child(header);
        let books = match &self.state {
            State::Loading => return Some(pane.child(label("details-loading"))),
            State::Missing => return Some(pane.child(label("details-missing"))),
            State::Ready(books) => books,
        };
        let cards =
            books
                .iter()
                .zip(&selection.works)
                .enumerate()
                .map(|(index, (book, (key, _)))| {
                    let lookup = key.clone();
                    let b = &book.bibliography;
                    let year = b.year.map(|y| format!("  ({y})")).unwrap_or_default();
                    let mut lines = vec![
                        b.authors
                            .iter()
                            .map(author_name)
                            .collect::<Vec<_>>()
                            .join("; "),
                    ];
                    lines.extend(b.container_title.clone());
                    lines.extend(b.doi.as_ref().map(|value| format!("DOI  {value}")));
                    lines.extend(
                        b.abstract_text
                            .as_ref()
                            .map(|text| format!("\n{}\n{text}", label("details-abstract"))),
                    );
                    v_flex()
                        .w_full()
                        .flex_shrink_0()
                        .gap_2()
                        .child(
                            h_flex()
                                .gap_2()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_color(rgb(ACCENT))
                                        .child(format!("@{key}{year}")),
                                )
                                .child(
                                    Button::new(("citation-pdf", index))
                                        .small()
                                        .outline()
                                        .label(label("details-pdf"))
                                        .on_click(cx.listener(move |panel, _, _, cx| {
                                            if panel.session.current && !panel.blocked() {
                                                panel.details.open_pdf(index, cx);
                                            }
                                        })),
                                ),
                        )
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(b.title.clone()),
                        )
                        .child(
                            Button::new(("citation-find", index))
                                .small()
                                .outline()
                                .label(label("lookup-site"))
                                .on_click(cx.listener(move |panel, _, window, cx| {
                                    panel.find_key(&lookup, window, cx);
                                })),
                        )
                        .child(SelectableText::new(
                            ("citation-info", index),
                            lines.join("\n"),
                        ))
                });
        Some(
            pane.child(
                v_flex()
                    .id("citation-books")
                    .overflow_y_scroll()
                    .min_h_0()
                    .flex_1()
                    .gap_4()
                    .pr_2()
                    .children(cards),
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_current_project_keys_and_library_records_can_open_in_citation_order()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let db = folder.path().join("library.sqlite3");
        crate::ui::document_samples::seed(&db)?;
        let [alpha, beta] = crate::ui::document_samples::keys(&db)?;
        let mut project: Project = serde_json::from_value(serde_json::json!({
            "name":"Test", "format":"word", "syntax":"standard", "path":folder.path().join("paper.docx"),
            "word_identity":SqliteStore::bind_word(&db)?, "digest":"",
            "ids":[1,2], "keys":[alpha,beta]
        }))?;
        let works = [(beta, ReferenceId(2)), (alpha.clone(), ReferenceId(1))];
        let result = records(&db, &project, &works).ok_or("failed to load selection")?;
        assert_eq!(result[0].bibliography.title, "Beta sample");
        assert_eq!(result[1].bibliography.title, "Alpha sample");
        assert!(records(&db, &project, &[(alpha, ReferenceId(2))]).is_none());
        // Even a key that matches the local spelling is not a public ID.
        project.keys[1] = "Beta".into();
        assert!(records(&db, &project, &works).is_none());
        assert!(records(&db, &project, &[("Beta".into(), ReferenceId(2))]).is_none());
        project.word_identity = Some("other".into());
        assert!(records(&db, &project, &works[1..]).is_none());
        Ok(())
    }

    #[test]
    fn published_keys_and_approved_aliases_can_open_the_same_record_in_any_order()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let db = folder.path().join("library.sqlite3");
        crate::ui::document_samples::seed(&db)?;
        let [alpha, beta] = crate::ui::document_samples::keys(&db)?;
        let other = folder.path().join("other.sqlite3");
        crate::ui::document_samples::seed(&other)?;
        SqliteStore::bind_word(&other)?;
        for format in ["word", "odt"] {
            for keys in [[alpha.as_str(), "OldKey"], ["OldKey", alpha.as_str()]] {
                let mut project: Project = serde_json::from_value(serde_json::json!({
                    "name":"Test", "format":format, "syntax":"standard", "path":folder.path().join("paper"),
                    "word_identity":SqliteStore::bind_word(&db)?, "digest":"",
                    "ids":[1,1], "keys":keys, "bindings":{"OldKey":alpha}
                }))?;
                let works = keys.map(|key| (key.to_owned(), ReferenceId(1)));
                let result = records(&db, &project, &works).ok_or("missing alias")?;
                assert_eq!(result.len(), 2);
                assert_eq!(result[0], result[1]);
                assert!(records(&other, &project, &works).is_none());
                assert!(records(&db, &project, &[("Unknown".into(), ReferenceId(1))]).is_none());
                assert!(records(&db, &project, &[("OldKey".into(), ReferenceId(2))]).is_none());
                project.bindings.insert("OldKey".into(), beta.clone());
                assert!(records(&db, &project, &works).is_none());
            }
        }
        Ok(())
    }
}
