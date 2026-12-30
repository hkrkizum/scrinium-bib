//! Column changes preserve the configured width and visibility of each field.
use crate::ui::layout::Layout;

impl Layout {
    /// Move one row within the settings list and persist the new table order.
    pub(crate) fn move_column(&mut self, index: usize, down: bool) -> std::io::Result<bool> {
        let Some(next) = index.checked_add_signed(if down { 1 } else { -1 }) else {
            return Ok(false);
        };
        if index >= self.columns.len() || next >= self.columns.len() {
            return Ok(false);
        }
        self.columns.swap(index, next);
        self.save()?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use crate::ui::layout::Layout;

    #[test]
    fn moving_live_and_hidden_columns_persists_their_order_and_properties() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("library.sqlite3");
        let mut layout = Layout::load(&path);
        let original = layout.columns.clone();
        let last = original.len() - 1;
        assert!(!layout.move_column(0, false)?);
        assert!(!layout.move_column(last, true)?);
        assert!(!layout.move_column(original.len(), false)?);
        assert_eq!(layout.columns, original);
        assert!(layout.move_column(0, true)?);
        assert!(layout.move_column(last, false)?);
        let mut expected = original;
        expected.swap(0, 1);
        expected.swap(last, last - 1);
        assert_eq!(Layout::load(&path).columns, expected);
        Ok(())
    }
}
