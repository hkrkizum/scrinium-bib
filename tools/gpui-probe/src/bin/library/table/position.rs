//! Explicit jumps use the selected unit; background refreshes use a stable ID.
use crate::pagination;
use reference_domain::ReferenceId;

/// Capture the top work independently of the keyboard selection.
#[derive(Clone, Copy)]
pub(crate) struct Anchor {
    id: ReferenceId,
    position: usize,
}

impl Anchor {
    /// Remember a loaded position, including positions reached by the wheel.
    pub(crate) fn capture(ids: &[ReferenceId], position: usize) -> Option<Self> {
        ids.get(position).map(|&id| Self { id, position })
    }

    /// A deleted or filtered work yields its previous bounded rank.
    pub(crate) fn resolve(self, ids: &[ReferenceId]) -> usize {
        ids.iter()
            .position(|id| *id == self.id)
            .unwrap_or_else(|| self.position.min(ids.len().saturating_sub(1)))
    }
}

/// Use the same hint for startup, preference changes and the in-list switch.
pub(crate) fn jump_hint(paged: bool) -> &'static str {
    if paged { "page-number" } else { "rank" }
}

/// Convert the current visible unit to a zero-based offset.
pub(crate) fn jump_target(paged: bool, text: &str, total: u64) -> Option<u32> {
    if paged {
        pagination::offset_for_page(text, total)
    } else {
        pagination::offset_for_rank(text, total)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_placeholder_and_jump_unit_always_match() {
        for (paged, key, target) in [(true, "page-number", 50), (false, "rank", 1)] {
            assert_eq!(jump_hint(paged), key);
            assert_eq!(jump_target(paged, "2", 100_000), Some(target));
            assert_eq!(jump_target(paged, "0", 100_000), None);
        }
    }

    #[test]
    fn passive_refresh_preserves_the_top_id_even_after_a_large_import() -> Result<(), &'static str>
    {
        let mut ids: Vec<_> = (1..=100_000).map(ReferenceId).collect();
        let anchor = Anchor::capture(&ids, 49_999).ok_or("no anchor")?;
        assert_eq!(anchor.resolve(&ids), 49_999);
        ids.insert(0, ReferenceId(100_001));
        assert_eq!(anchor.resolve(&ids), 50_000);
        assert_eq!(ids[anchor.resolve(&ids)], ReferenceId(50_000));
        Ok(())
    }

    #[test]
    fn a_removed_anchor_clamps_to_an_existing_position_or_zero() -> Result<(), &'static str> {
        let ids = [ReferenceId(72), ReferenceId(31), ReferenceId(42)];
        let anchor = Anchor::capture(&ids, 2).ok_or("no anchor")?;
        assert_eq!(anchor.resolve(&ids[..2]), 1);
        assert_eq!(anchor.resolve(&[]), 0);
        assert!(Anchor::capture(&ids, 3).is_none());
        Ok(())
    }
}
