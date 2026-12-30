//! Resolve the row again at invocation; menus and prompts can outlive a page.
use crate::ui::{LibraryView, files, label, style_clipboard, table::Table, worker::Command};
use gpui::{App, Context, Entity, PromptButton, PromptLevel, Window, prelude::*, px};
use gpui_kit::component::{
    WindowExt as _,
    menu::{PopupMenu, PopupMenuItem},
};
use reference_application::{ListPdf, ListRow, TrashEntry};
use reference_domain::ReferenceId;
use std::rc::Rc;

#[cfg(test)]
mod tests;

enum Action {
    Preview { output: bool },
    Edit,
    CopyKeys(Rc<[ReferenceId]>, bool),
    Copy(String),
    ViewPdf,
    Attach,
    Check(bool),
    Trash,
    Restore(TrashEntry),
}

/// Stable identity for a virtual row and, in the trash, its specific entry.
#[derive(Clone, Copy)]
pub(super) struct Target {
    generation: u64,
    index: usize,
    id: ReferenceId,
    receipt: Option<TrashEntry>,
}

impl Target {
    /// Snapshot the row identity, without modifying focus or either selection.
    pub(super) fn new(generation: u64, index: usize, row: &ListRow) -> Self {
        Self {
            generation,
            index,
            id: row.id,
            receipt: row.trash,
        }
    }

    fn row(self, table: &Table, generation: u64, trash: bool) -> Option<&ListRow> {
        if generation != self.generation
            || self.receipt.is_some() != trash
            || self.receipt.is_some_and(|entry| entry.work_id != self.id)
            || !table.visible.contains(&self.index)
            || table.ids.get(self.index) != Some(&self.id)
        {
            return None;
        }
        table
            .current()?
            .get(self.index)
            .filter(|row| row.id == self.id && row.trash == self.receipt)
    }

    fn citations<'a>(&'a self, table: &'a Table) -> &'a [ReferenceId] {
        if table.picks.contains(self.id) {
            table.picks.ids()
        } else {
            std::slice::from_ref(&self.id)
        }
    }

    fn confirmed(self, answer: Option<usize>, edit: Option<ReferenceId>) -> Option<Command> {
        (answer == Some(1) && edit != Some(self.id) && self.receipt.is_none())
            .then(|| Command::MoveToTrash(vec![self.id]))
    }

    fn resolve(self, view: &LibraryView) -> Option<&ListRow> {
        self.row(&view.results, view.query.generation, view.query.in_trash())
    }

    fn enabled(self, action: &Action, view: &LibraryView, cx: &App) -> bool {
        if view.unavailable || view.editor.saving {
            return false;
        }
        let panel = &view.classification;
        match action {
            Action::Trash | Action::Restore(_) => {
                !panel.busy()
                    && panel.form.is_none()
                    && !panel.selection.confirming_delete()
                    && view.edit_id() != Some(self.id)
            }
            Action::Check(checked) => {
                !panel.busy() && panel.selection.checked.contains(&self.id) != *checked
            }
            Action::Edit => {
                !panel.busy()
                    && !view.editor.composing(cx)
                    && view.editing.as_ref().is_none_or(|edit| {
                        edit.original.id == self.id || !view.editor.changed_from(&edit.original, cx)
                    })
            }
            Action::CopyKeys(ids, _) => self.citations(&view.results) == ids.as_ref(),
            _ => true,
        }
    }

    /// Capture selection order only when the menu opens, never when rendering a row.
    pub(super) fn menu(self, owner: &Entity<LibraryView>, menu: PopupMenu, cx: &App) -> PopupMenu {
        let view = owner.read(cx);
        let Some(row) = self.resolve(view) else {
            return menu;
        };
        let item = |key: &'static str, action: Action| {
            let owner = owner.clone();
            let caption = match &action {
                Action::CopyKeys(ids, _) if ids.len() > 1 => {
                    format!("{}  ({}{})", label(key), ids.len(), label("count"))
                }
                _ => label(key).to_owned(),
            };
            PopupMenuItem::new(caption)
                .disabled(!self.enabled(&action, view, cx))
                .on_click(move |_, window, cx| {
                    owner.update(cx, |view, cx| {
                        if !window.has_active_dialog(cx) && self.enabled(&action, view, cx) {
                            self.invoke(&action, view, window, cx);
                        }
                    });
                })
        };
        let checked = view.classification.selection.checked.contains(&self.id);
        let check = item(
            if checked { "row-uncheck" } else { "row-check" },
            Action::Check(!checked),
        );
        let title = item("row-copy-title", Action::Copy(row.title.clone()));
        let menu = menu.min_w(px(204.)).max_w(px(360.));
        if let Some(entry) = self.receipt {
            return menu
                .item(item("restore", Action::Restore(entry)))
                .separator()
                .item(title)
                .item(check);
        }

        let edit = if view.edit_id() == Some(self.id) {
            "resume-edit"
        } else {
            "edit"
        };
        let ids = Rc::<[ReferenceId]>::from(self.citations(&view.results));
        menu.item(item("detail", Action::Preview { output: false }))
            .item(item(edit, Action::Edit))
            .item(item("detail-output-open", Action::Preview { output: true }))
            .separator()
            .item(item("copy-key", Action::CopyKeys(ids.clone(), false)))
            .item(item("copy-citation", Action::CopyKeys(ids, true)))
            .item(title)
            .when(!row.doi.is_empty(), |menu| {
                menu.item(item("row-copy-doi", Action::Copy(row.doi.clone())))
            })
            .when(!row.pmid.is_empty(), |menu| {
                menu.item(item("row-copy-pmid", Action::Copy(row.pmid.clone())))
            })
            .separator()
            .when(
                !matches!(row.pdf, ListPdf::None | ListPdf::Unresolved),
                |menu| menu.item(item("row-open-pdf", Action::ViewPdf)),
            )
            .item(item("row-attachments", Action::Attach))
            .separator()
            .item(check)
            .item(item("move-trash", Action::Trash).danger())
    }

    fn invoke(
        self,
        action: &Action,
        view: &mut LibraryView,
        window: &mut Window,
        cx: &mut Context<LibraryView>,
    ) {
        let Some(row) = self.resolve(view) else {
            return;
        };
        match action {
            Action::Preview { output } => {
                view.set_detail_output(*output);
                view.reveal_inspector(cx);
                if view.results.picks.contains(self.id) {
                    view.selected = Some(self.id);
                    view.show_selection(window, cx);
                } else {
                    view.select_row(self.index, false, false, window, cx);
                }
            }
            Action::Edit => {
                // The enabled check allows replacing only a clean, idle editor.
                if view.edit_id().is_some_and(|id| id != self.id) {
                    view.reset_editor(window, cx);
                }
                view.begin_edit(self.id, window, cx);
            }
            Action::CopyKeys(ids, formatted) if ids.len() > 1 => view.copy_keys(*formatted, cx),
            Action::CopyKeys(_, formatted) => {
                let key = row.key.clone();
                if *formatted && view.copy_into_project(vec![self.id], cx) {
                    return;
                }
                if let Some(text) = crate::ui::naming::copy_text(
                    &view.prefs.library.copy_format,
                    std::slice::from_ref(&key),
                    *formatted,
                ) {
                    view.copy_row_text(text, cx);
                }
            }
            Action::Copy(value) => view.copy_row_text(value.clone(), cx),
            Action::ViewPdf => self.open_pdf(view, cx),
            Action::Attach => files::open_files(view.database.clone(), Some(self.id), cx),
            Action::Check(checked) => {
                view.classification.selection.set(self.id, *checked);
                cx.notify();
            }
            Action::Trash => self.prompt(&row.key, window, cx),
            Action::Restore(entry) => {
                view.send_action(Command::Restore(vec![*entry]), "restored", cx)
            }
        }
    }

    fn prompt(self, key: &str, window: &mut Window, cx: &mut Context<LibraryView>) {
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!("{}   {key}", label("row-trash")),
            Some(label("restore-hint")),
            &[
                PromptButton::cancel(label("cancel")),
                PromptButton::new(label("move-trash")),
            ],
            cx,
        );
        cx.spawn_in(window, async move |view, cx| {
            let answer = answer.await.ok();
            // Closing the window or invalidating the row cancels this request.
            let _ = view.update_in(cx, |view, _, cx| {
                if let Some(command) = self.confirmed(answer, view.edit_id())
                    && self.resolve(view).is_some()
                    && self.enabled(&Action::Trash, view, cx)
                {
                    view.send_action(command, "moved", cx);
                }
            });
        })
        .detach();
    }

    fn open_pdf(self, view: &LibraryView, cx: &mut Context<LibraryView>) {
        let db = view.database.clone();
        let task = cx
            .background_executor()
            .spawn(async move { files::row_pdf(&db, self.id) });
        cx.spawn(async move |view, cx| {
            let file = task.await;
            // A closed library no longer owns the viewer request.
            let _ = view.update(cx, |view, cx| {
                if self.resolve(view).is_none() {
                    return;
                }
                match file {
                    Some((path, true)) => cx.open_with_system(&path),
                    Some((path, false)) => crate::ui::viewer::open_pdf(path, cx),
                    None => files::open_files(view.database.clone(), Some(self.id), cx),
                }
            });
        })
        .detach();
    }
}

impl LibraryView {
    fn copy_row_text(&mut self, value: String, cx: &mut Context<Self>) {
        style_clipboard::plain(value, cx);
        self.results.notice = Some("keys-copied");
        cx.notify();
    }
}
