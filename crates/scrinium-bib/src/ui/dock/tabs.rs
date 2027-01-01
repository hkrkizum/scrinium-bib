#[derive(Default)]
pub(crate) struct Tabs {
    pub active: usize,
    pub left: usize,
    pub right: Option<usize>,
}

impl Tabs {
    pub fn select(&mut self, index: usize) {
        if index != self.left && self.right != Some(index) {
            if self.right == Some(self.active) {
                self.right = Some(index);
            } else {
                self.left = index;
            }
        }
        self.active = index;
    }

    pub fn split(&mut self, count: usize) {
        if self.right.is_some() {
            self.left = self.active;
            self.right = None;
        } else if count > 1 {
            self.left = 0;
            self.right = Some(if self.active == 0 {
                count - 1
            } else {
                self.active
            });
        }
    }

    pub fn remove(&mut self, index: usize) -> bool {
        if index == 0 {
            return false;
        }
        if index == self.left || self.right == Some(index) {
            self.left = if index == self.left {
                self.right.unwrap_or(index - 1)
            } else {
                self.left
            };
            self.active = self.left;
            self.right = None;
        }
        let adjust = |i: usize| i - usize::from(i > index);
        self.active = adjust(self.active);
        self.left = adjust(self.left);
        self.right = self.right.map(adjust);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compare_two_documents_without_duplicating_the_view() {
        let mut tabs = Tabs::default();
        tabs.select(1);
        tabs.split(3);
        assert_eq!((tabs.left, tabs.right, tabs.active), (0, Some(1), 1));
        tabs.select(0);
        tabs.select(2);
        assert_eq!((tabs.left, tabs.right, tabs.active), (2, Some(1), 2));
        tabs.select(1);
        assert_eq!((tabs.left, tabs.right), (2, Some(1)));
        tabs.split(3);
        assert_eq!((tabs.left, tabs.right), (1, None));
    }

    #[test]
    fn closing_or_detaching_reindexes_only_remaining_tabs() {
        let mut tabs = Tabs::default();
        tabs.select(3);
        tabs.split(4);
        assert!(!tabs.remove(0));
        assert!(tabs.remove(1));
        assert_eq!((tabs.left, tabs.right, tabs.active), (0, Some(2), 2));
        tabs.select(0);
        tabs.select(1);
        assert!(tabs.remove(1));
        assert_eq!((tabs.left, tabs.right, tabs.active), (1, None, 1));
        assert!(tabs.remove(1));
        assert_eq!((tabs.left, tabs.right, tabs.active), (0, None, 0));
    }

    #[test]
    fn library_can_split_only_with_an_open_document() {
        let mut tabs = Tabs::default();
        tabs.split(1);
        assert_eq!(tabs.right, None);
        tabs.split(2);
        assert_eq!((tabs.left, tabs.right), (0, Some(1)));
    }
}
