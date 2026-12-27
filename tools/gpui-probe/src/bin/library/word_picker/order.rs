//! The implicit single search hit only exists before a user starts a list.
//! Editing a list never picks an additional work merely because it has focus.

pub(crate) const LIMIT: usize = 20;

#[derive(Clone, Copy)]
pub(crate) enum Adjustment {
    Up,
    Down,
    Remove,
}

pub(crate) struct Order<T> {
    pub(crate) items: Vec<T>,
    pub(crate) active: usize,
    explicit: bool,
}

impl<T: Clone> Order<T> {
    pub(crate) fn new(items: Vec<T>) -> Self {
        Self {
            explicit: !items.is_empty(),
            items,
            active: 0,
        }
    }

    pub(crate) fn selection<'a>(&'a self, candidate: Option<&'a T>) -> &'a [T] {
        if self.explicit {
            &self.items
        } else {
            candidate.map_or(&[], std::slice::from_ref)
        }
    }

    pub(crate) fn add(&mut self, candidate: &T, same: impl Fn(&T, &T) -> bool) -> bool {
        if self.items.len() >= LIMIT || self.items.iter().any(|v| same(v, candidate)) {
            return false;
        }
        self.explicit = true;
        self.active = self.items.len();
        self.items.push(candidate.clone());
        true
    }

    pub(crate) fn adjust(&mut self, index: usize, action: Adjustment) {
        if index >= self.items.len() {
            return;
        }
        match action {
            Adjustment::Remove => {
                self.items.remove(index);
                self.active = index.min(self.items.len().saturating_sub(1));
            }
            Adjustment::Up if index > 0 => {
                self.items.swap(index, index - 1);
                self.active = index - 1;
            }
            Adjustment::Down if index + 1 < self.items.len() => {
                self.items.swap(index, index + 1);
                self.active = index + 1;
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_enter_is_single_but_removed_items_never_reappear() {
        let mut order = Order::new(vec![]);
        assert_eq!(order.selection(Some(&1)), &[1]);
        assert!(order.add(&2, i32::eq));
        assert_eq!(order.selection(Some(&1)), &[2]);
        order.adjust(0, Adjustment::Remove);
        assert!(order.selection(Some(&1)).is_empty());
    }

    #[test]
    fn editing_keeps_document_order_and_never_implicitly_appends_the_search_hit() {
        let mut order = Order::new(vec![4, 2]);
        assert_eq!(order.selection(Some(&1)), &[4, 2]);
        assert!(!order.add(&2, i32::eq));
        assert!(order.add(&1, i32::eq));
        order.adjust(2, Adjustment::Up);
        assert_eq!(order.active, 1);
        order.adjust(0, Adjustment::Down);
        assert_eq!(order.selection(None), &[1, 4, 2]);
        order.adjust(1, Adjustment::Remove);
        order.adjust(100, Adjustment::Up);
        order.adjust(0, Adjustment::Up);
        order.adjust(1, Adjustment::Down);
        assert_eq!(order.selection(None), &[1, 2]);
    }

    #[test]
    fn no_duplicate_identifier_or_twenty_first_item() {
        let mut order = Order::new(vec![(1, "old")]);
        assert!(!order.add(&(1, "changed"), |a, b| a.0 == b.0));
        let mut full = Order::new((1..=20).collect());
        assert!(!full.add(&21, i32::eq));
        full.adjust(19, Adjustment::Remove);
        assert!(full.add(&21, i32::eq));
        assert_eq!(full.selection(None).len(), 20);
    }
}
