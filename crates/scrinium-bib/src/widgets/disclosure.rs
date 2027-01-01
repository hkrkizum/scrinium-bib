//! Independent, initially open sections for sidebar groups.
use gpui::{SharedString, prelude::*};
use gpui_kit::{
    assets::IconName,
    component::{
        Sizable as _,
        button::{Button, ButtonVariants as _},
    },
};

/// Local visibility only. Selection and drafts remain with the owning view.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Disclosure {
    collapsed: bool,
}

impl Disclosure {
    /// Whether the section body should be rendered.
    pub(crate) fn is_open(self) -> bool {
        !self.collapsed
    }

    /// Reverse the current presentation without changing sibling sections.
    pub(crate) fn toggle(&mut self) {
        self.collapsed = !self.collapsed;
    }

    /// Reveal the section when an action needs to show a specific row.
    pub(crate) fn open(&mut self) {
        self.collapsed = false;
    }

    /// Build a focusable heading. Keep secondary actions outside this button.
    pub(crate) fn header(self, id: &'static str, title: impl Into<SharedString>) -> Button {
        let title = title.into();
        Button::new(id)
            .small()
            .ghost()
            .justify_start()
            .min_w_0()
            .px_1()
            .icon(if self.is_open() {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            })
            .aria_expanded(self.is_open())
            .accessibility_label(title.clone())
            .tooltip(title.clone())
            .label(title)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_one_group_keeps_its_neighbors_and_reopening_is_idempotent() {
        let mut groups = [Disclosure::default(); 3];
        assert!(groups.iter().all(|group| group.is_open()));
        groups[0].toggle();
        groups[2].toggle();
        assert_eq!(groups.map(Disclosure::is_open), [false, true, false]);
        groups[0].open();
        groups[0].open();
        assert_eq!(groups.map(Disclosure::is_open), [true, true, false]);
        groups[2].toggle();
        assert!(groups.iter().all(|group| group.is_open()));
    }
}
