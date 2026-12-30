//! Translate one-based page numbers to bounded search offsets.

/// The library requests at most this many works for a single page.
pub(crate) const PAGE_SIZE: u32 = 50;

/// Number of pages including the final partial page.
pub(crate) fn page_count(total: u64) -> u64 {
    total.div_ceil(u64::from(PAGE_SIZE))
}

/// One-based position of the current page.
pub(crate) fn page_number(offset: u32) -> u32 {
    offset / PAGE_SIZE + 1
}

/// Accept ASCII or full-width digits only if the page exists and its offset fits.
pub(crate) fn offset_for_page(input: &str, total: u64) -> Option<u32> {
    offset_for_rank(input, page_count(total))?.checked_mul(PAGE_SIZE)
}

/// Convert the one-based visible rank into a zero-based row.
pub(crate) fn offset_for_rank(input: &str, total: u64) -> Option<u32> {
    let page = input.trim().chars().try_fold(0_u32, |value, c| {
        let digit = match c {
            '\u{ff10}'..='\u{ff19}' => u32::from(c) - 0xff10,
            _ => c.to_digit(10)?,
        };
        value.checked_mul(10)?.checked_add(digit)
    })?;
    let offset = page.checked_sub(1)?;
    (u64::from(offset) < total).then_some(offset)
}

/// Recover from removals without walking back through empty pages.
pub(crate) fn clamp_offset(offset: u32, total: u64) -> u32 {
    let last_index = u64::from(offset).min(total.saturating_sub(1)) as u32;
    last_index / PAGE_SIZE * PAGE_SIZE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jumps_to_first_middle_arbitrary_and_last_pages_of_a_large_library() {
        assert_eq!(page_count(100_000), 2_000);
        assert_eq!(offset_for_rank("61701", 100_000), Some(61_700));
        assert_eq!(offset_for_rank("100001", 100_000), None);
        for (page, offset) in [(1, 0), (1001, 50_000), (1235, 61_700), (2000, 99_950)] {
            assert_eq!(offset_for_page(&page.to_string(), 100_000), Some(offset));
            assert_eq!(page_number(offset), page);
        }
        assert_eq!(offset_for_page(" \u{ff12} ", 51), Some(50));
        assert_eq!(page_count(51), 2);
    }

    #[test]
    fn invalid_or_unrepresentable_pages_never_issue_a_search() {
        for input in [
            "",
            " ",
            "0",
            "-1",
            "+1",
            "1.5",
            "x",
            "2001",
            "99999999999999999999",
        ] {
            assert_eq!(offset_for_page(input, 100_000), None);
        }
        assert_eq!(offset_for_page("1", 0), None);
        assert_eq!(offset_for_page("100000000", u64::MAX), None);
    }

    #[test]
    fn shrinking_results_jump_directly_to_the_last_valid_page() {
        assert_eq!(clamp_offset(99_950, 100_000), 99_950);
        assert_eq!(clamp_offset(99_950, 51), 50);
        assert_eq!(clamp_offset(99_950, 50), 0);
        assert_eq!(clamp_offset(99_950, 0), 0);
        assert_eq!(page_count(0), 0);
    }
}
