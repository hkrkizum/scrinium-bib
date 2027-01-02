//! Right clicks on the expanded sidebar and its rail share the same commands.
use super::{Label, LabelKind, LibraryView, Scope, label};
use crate::ui::classification::Classification;
use crate::ui::layout::LabelMove;
use gpui::{Context, Window, px};
use gpui_kit::component::{
    WindowExt as _,
    menu::{PopupMenu, PopupMenuItem},
};
use reference_application::TrashEntry;
use reference_domain::ReferenceId;

/// A stable navigation target for the expanded sidebar or its icon rail.
#[derive(Clone, Copy)]
pub(super) enum Entry {
    Scope(Scope),
    Section(LabelKind),
    Views,
}

enum Action {
    Open(Scope),
    New(LabelKind),
    Rename(Label),
    Move(Label, LabelMove),
    Links(Label, bool, Vec<ReferenceId>),
    Restore(Vec<TrashEntry>),
    Views,
    Search,
}

impl Action {
    fn enabled(&self, panel: &Classification, scope: Scope, ready: bool) -> bool {
        if panel.busy() || panel.form.is_some() {
            return false;
        }
        let selected = &panel.selection;
        match self {
            Self::Open(Scope::Label(id)) => panel.labels.iter().any(|item| item.id == *id),
            Self::Open(_) | Self::Views | Self::Search => true,
            Self::New(_) => scope != Scope::Trash,
            Self::Rename(item) | Self::Move(item, _) => {
                scope != Scope::Trash && panel.labels.contains(item)
            }
            Self::Links(item, assign, ids) => {
                scope != Scope::Trash
                    && ready
                    && panel.labels.contains(item)
                    && selected.can_change(item.id, *assign)
                    && selected.checked.iter().eq(ids)
            }
            Self::Restore(entries) => {
                scope == Scope::Trash
                    && ready
                    && !selected.confirming_delete()
                    && selected.trash_targets().as_ref() == Some(entries)
            }
        }
    }

    fn available(&self, view: &LibraryView) -> bool {
        !view.unavailable
            && !view.editor.saving
            && self.enabled(
                &view.classification,
                view.query.scope,
                view.results.ready && !view.results.pending,
            )
            && match self {
                Self::Move(item, direction) => {
                    view.layout
                        .can_move_label(&view.classification.labels, item, *direction)
                }
                _ => true,
            }
    }

    fn caption(&self) -> String {
        let key = match self {
            Self::Open(Scope::All) => "all-works",
            Self::Open(Scope::Trash) => "trash",
            Self::Open(Scope::Label(_)) => "side-open",
            Self::New(LabelKind::Tag) => "add-tag",
            Self::New(LabelKind::Collection) => "add-collection",
            Self::Rename(_) => "rename",
            Self::Move(_, LabelMove::First) => "side-first",
            Self::Move(_, LabelMove::Up) => "side-up",
            Self::Move(_, LabelMove::Down) => "side-down",
            Self::Move(_, LabelMove::Last) => "side-last",
            Self::Move(item, LabelMove::Reset) => match item.kind {
                LabelKind::Tag => "side-reset-tags",
                LabelKind::Collection => "side-reset-collections",
            },
            Self::Links(_, true, _) => "side-add",
            Self::Links(_, false, _) => "side-remove",
            Self::Restore(_) => "side-restore",
            Self::Views => "side-views",
            Self::Search => "side-search",
        };
        let count = match self {
            Self::Links(_, _, ids) => ids.len(),
            Self::Restore(entries) => entries.len(),
            _ => 0,
        };
        if count > 0 {
            format!("{}  ({count}{})", label(key), label("count"))
        } else {
            label(key).into()
        }
    }

    fn apply(&self, view: &mut LibraryView, window: &mut Window, cx: &mut Context<LibraryView>) {
        match self {
            Self::Open(scope) => view.switch_scope(*scope, cx),
            Self::New(kind) => {
                view.reveal_sidebar(cx);
                view.open_label_form(*kind, None, window, cx);
            }
            Self::Rename(item) => {
                view.reveal_sidebar(cx);
                view.open_label_form(item.kind, Some(item.clone()), window, cx);
            }
            Self::Links(item, assign, _) => view.change_links(item.id, *assign, cx),
            Self::Move(item, direction) => {
                if view
                    .layout
                    .move_label(&mut view.classification.labels, item, *direction)
                    .is_err()
                {
                    view.results.notice = Some("action-failed");
                }
                cx.notify();
            }
            Self::Restore(_) => view.restore_checked(cx),
            Self::Views => view.open_saved_views(window, cx),
            Self::Search => view.open_search(window, cx),
        }
    }
}

impl Entry {
    /// Capture the selection when the menu opens and validate it again on activation.
    pub(super) fn popup(
        self,
        cx: &Context<LibraryView>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + use<> {
        let owner = cx.entity();
        move |menu, _, cx| {
            let view = owner.read(cx);
            let generation = view.query.generation;
            let panel = &view.classification;
            let button = |action: Action| {
                let owner = owner.clone();
                PopupMenuItem::new(action.caption())
                    .disabled(!action.available(view))
                    .on_click(move |_, window, cx| {
                        owner.update(cx, |view, cx| {
                            // A reload, a changed checkbox or a replaced trash entry
                            // invalidates the target while a menu is open.
                            if !window.has_active_dialog(cx)
                                && view.query.generation == generation
                                && action.available(view)
                            {
                                action.apply(view, window, cx);
                            }
                        });
                    })
            };
            let menu = menu.min_w(px(204.)).max_w(px(360.));
            match self {
                Self::Views => menu
                    .item(button(Action::Views))
                    .item(button(Action::Search)),
                Self::Section(kind) => menu.item(button(Action::New(kind))),
                Self::Scope(Scope::All) => menu
                    .item(button(Action::Open(Scope::All)))
                    .separator()
                    .item(button(Action::New(LabelKind::Collection)))
                    .item(button(Action::New(LabelKind::Tag))),
                Self::Scope(Scope::Trash) => {
                    menu.item(button(Action::Open(Scope::Trash)))
                        .item(button(Action::Restore(
                            panel.selection.trash_targets().unwrap_or_default(),
                        )))
                }
                Self::Scope(scope @ Scope::Label(id)) => {
                    let Some(item) = panel.labels.iter().find(|item| item.id == id) else {
                        return menu;
                    };
                    let name = if item.name.chars().count() > 22 {
                        format!("{}\u{2026}", item.name.chars().take(21).collect::<String>())
                    } else {
                        item.name.clone()
                    };
                    let menu = menu.label(name).item(button(Action::Open(scope)));
                    if view.query.in_trash() {
                        return menu;
                    }
                    let targets: Vec<_> = panel.selection.checked.iter().copied().collect();
                    let menu = menu
                        .item(button(Action::Rename(item.clone())))
                        .item(button(Action::New(item.kind)))
                        .separator()
                        .item(button(Action::Links(item.clone(), true, targets.clone())))
                        .item(button(Action::Links(item.clone(), false, targets)));
                    let moves = [
                        LabelMove::First,
                        LabelMove::Up,
                        LabelMove::Down,
                        LabelMove::Last,
                        LabelMove::Reset,
                    ];
                    moves.into_iter().fold(menu.separator(), |menu, direction| {
                        menu.item(button(Action::Move(item.clone(), direction)))
                    })
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reference_domain::LabelId;

    #[test]
    fn sidebar_move_targets_the_original_label_without_needing_a_checked_work() {
        let tag = Label {
            id: LabelId(3),
            kind: LabelKind::Tag,
            name: "Focus".into(),
        };
        let action = Action::Move(tag.clone(), LabelMove::First);
        let mut panel = Classification::default();
        panel.labels.push(tag);
        assert!(action.enabled(&panel, Scope::All, true));
        assert!(!action.enabled(&panel, Scope::Trash, true));
        panel.pending = Some("membership-saved");
        assert!(!action.enabled(&panel, Scope::All, true));
        panel.pending = None;
        panel.labels[0].name = "Changed".into();
        assert!(!action.enabled(&panel, Scope::All, true));
    }

    #[test]
    fn membership_changes_follow_the_clicked_label_and_the_original_checked_works() {
        let item = Label {
            id: LabelId(3),
            kind: LabelKind::Tag,
            name: "Focus".into(),
        };
        let (a, b) = (ReferenceId(1), ReferenceId(2));
        let mut panel = Classification::default();
        panel.labels.push(item.clone());
        panel.selection.refresh([a, b], vec![(a, item.id)], vec![]);
        panel.selection.set(a, true);
        let add = Action::Links(item.clone(), true, vec![a]);
        let remove = Action::Links(item.clone(), false, vec![a]);
        assert!(!add.enabled(&panel, Scope::All, true));
        assert!(remove.enabled(&panel, Scope::All, true));
        assert!(!remove.enabled(&panel, Scope::All, false));
        assert!(!remove.enabled(&panel, Scope::Trash, true));
        panel.selection.set(b, true);
        assert!(!remove.enabled(&panel, Scope::All, true));
        let both = Action::Links(item.clone(), true, vec![a, b]);
        assert!(both.enabled(&panel, Scope::All, true));
        panel.pending = Some("membership-saved");
        assert!(!both.enabled(&panel, Scope::All, true));
        panel.pending = None;
        panel.labels[0].name = "Other".into();
        assert!(!both.enabled(&panel, Scope::All, true));
        assert!(!Action::Rename(item).enabled(&panel, Scope::All, true));
    }

    #[test]
    fn restore_needs_the_same_checked_trash_entries_without_pending_deletion() {
        let mut panel = Classification::default();
        let a = ReferenceId(5);
        let session = reference_domain::TrashSession::default();
        let entry = session.issue(a, 12);
        panel.selection.refresh([a], vec![], vec![entry]);
        panel.selection.set(a, true);
        let restore = Action::Restore(vec![entry]);
        assert!(restore.enabled(&panel, Scope::Trash, true));
        assert!(!restore.enabled(&panel, Scope::All, true));
        assert!(!Action::New(LabelKind::Tag).enabled(&panel, Scope::Trash, true));
        panel.selection.request_delete();
        assert!(!restore.enabled(&panel, Scope::Trash, true));
        panel
            .selection
            .refresh([a], vec![], vec![session.issue(a, 13)]);
        panel.selection.set(a, true);
        assert!(!restore.enabled(&panel, Scope::Trash, true));
    }
}
