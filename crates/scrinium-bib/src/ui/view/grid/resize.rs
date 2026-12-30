//! Dragging a column edge is relative to the press position in window space.
use super::{ACCENT, Column};
use crate::ui::theme::rgb;
use crate::ui::{LibraryView, label, sort};
use gpui::{
    Context, Div, FontWeight, MouseButton, MouseDownEvent, Orientation, Role, div, prelude::*, px,
};
use gpui_kit::component::{h_flex, menu::ContextMenuExt as _};
use reference_application::SortColumn;

impl LibraryView {
    pub(super) fn column_header(&self, column: &Column, cx: &Context<Self>) -> Div {
        let name = column.name;
        let width = self.layout.column_width(column);
        let field = SortColumn::from_field(name);
        let marker = field.and_then(|col| sort::marker(self.query.sort, col));
        let accessible = if marker.is_some() {
            format!("{}  {}", label(name), sort::accessible(self.query.sort))
        } else {
            format!("{} {}", label("prefs-sort"), label(name))
        };
        let active = self.layout.resizing_column() == Some(name);
        h_flex()
            .w(px(f32::from(width)))
            .h_full()
            .flex_shrink_0()
            .child(
                h_flex()
                    .id(gpui::SharedString::from(format!("sort-{name}")))
                    .role(Role::Button)
                    .aria_label(accessible)
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .pl_1()
                    .mr(px(6.))
                    .cursor_pointer()
                    .hover(|d| d.bg(rgb(crate::ui::theme::HOVER)))
                    .font_weight(FontWeight::SEMIBOLD)
                    .when(width < 50 && marker.is_some(), |d| {
                        d.text_size(px(10.)).pl(px(2.))
                    })
                    .child(div().min_w_0().flex_1().truncate().child(sort::header_name(
                        name,
                        width,
                        marker.is_some(),
                    )))
                    .when_some(marker, |d, mark| {
                        d.text_color(rgb(ACCENT)).child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(if width < 50 { 9. } else { 11. }))
                                .child(mark),
                        )
                    })
                    .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                        if let Some(field) = field {
                            let next = if event.modifiers().shift {
                                sort::extend(this.query.sort, field)
                            } else {
                                this.query.sort.toggle(field)
                            };
                            this.sort_by(next, cx);
                        }
                    }))
                    .context_menu(Self::header_menu(field, cx))
                    .occlude(true),
            )
            .child(
                div()
                    .id(name)
                    .role(Role::Splitter)
                    .aria_orientation(Orientation::Vertical)
                    .aria_label(format!("{} {}", label(name), label("column-resize")))
                    .aria_min_numeric_value(f64::from(Column::MIN_WIDTH))
                    .aria_max_numeric_value(f64::from(Column::MAX_WIDTH))
                    .aria_numeric_value(f64::from(width))
                    .absolute()
                    .right(-px(4.))
                    .w(px(10.))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_col_resize()
                    .hover(|style| style.bg(rgb(crate::ui::theme::HANDLE)))
                    .when(active, |d| d.bg(rgb(crate::ui::theme::HANDLE)))
                    .child(div().w(px(2.)).h(px(18.)).bg(rgb(if active {
                        ACCENT
                    } else {
                        0xafc0c9
                    })))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            this.layout
                                .start_column_resize(name, f32::from(event.position.x));
                            window.prevent_default();
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    ),
            )
    }

    pub(super) fn release_column(&mut self, pointer: Option<f32>, cx: &mut Context<Self>) {
        if self.layout.finish_column_resize(pointer).is_err() {
            self.results.notice = Some("action-failed");
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use crate::ui::layout::Layout;
    use std::io;

    fn width(layout: &Layout, name: &str) -> io::Result<u16> {
        layout
            .columns
            .iter()
            .find(|col| col.name == name)
            .map(|col| layout.column_width(col))
            .ok_or(io::ErrorKind::NotFound.into())
    }

    #[test]
    fn title_tracks_the_pointer_and_only_the_released_width_is_saved() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("library.sqlite3");
        let mut layout = Layout::load(&path);
        let initial = width(&layout, "title")?;
        let original = layout.columns.clone();
        let visible: f32 = original
            .iter()
            .filter(|c| c.visible)
            .map(|c| f32::from(c.width))
            .sum();
        // No reserved edit cell in either the normal or trash table.
        assert_eq!(layout.grid_width(), 16. + 26. + visible);

        layout.start_column_resize("title", 433.25);
        assert!(layout.drag_column_to(489.25));
        assert_eq!(width(&layout, "title")?, initial + 56);
        assert_eq!(layout.grid_width(), 42. + visible + 56.);
        assert!(!layout.drag_column_to(489.3));
        assert_eq!(layout.columns, original);
        assert_eq!(Layout::load(&path).columns, original);

        layout.finish_column_resize(Some(472.25))?;
        assert_eq!(layout.resizing_column(), None);
        assert!(!layout.drag_column_to(900.));
        let mut expected = original.clone();
        for column in &mut expected {
            if column.name == "title" {
                column.width += 39;
            }
        }
        assert_eq!(layout.columns, expected);
        assert_eq!(Layout::load(&path).columns, expected);
        assert_eq!(
            Layout::load(&dir.path().join("other.sqlite3")).columns,
            original
        );
        Ok(())
    }

    #[test]
    fn shrinking_a_scrolled_column_keeps_the_scroll_range_until_release() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("library.sqlite3");
        let mut layout = Layout::load(&path);
        let initial = width(&layout, "tag")?;
        let extent = layout.grid_width();
        layout.start_column_resize("tag", 120.);
        assert!(layout.drag_column_to(-200.));
        assert_eq!(width(&layout, "tag")?, 46);
        assert_eq!(layout.grid_width(), extent);
        assert!(layout.drag_column_to(1200.));
        assert_eq!(width(&layout, "tag")?, 440);
        assert!(layout.drag_column_to(108.));
        assert_eq!(width(&layout, "tag")?, initial - 12);
        assert_eq!(layout.grid_width(), extent);
        // The mouse button went up outside the window: keep the last sample.
        layout.finish_column_resize(None)?;
        assert_eq!(layout.grid_width(), extent - 12.);
        assert_eq!(width(&Layout::load(&path), "tag")?, initial - 12);
        Ok(())
    }

    #[test]
    fn clicks_and_hidden_columns_do_not_rewrite_layout_preferences() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("library.sqlite3");
        let mut layout = Layout::load(&path);
        layout.start_column_resize("key", 10.);
        assert_eq!(layout.resizing_column(), None);
        layout.start_column_resize("pdf", 20.);
        assert_eq!(layout.resizing_column(), Some("pdf"));
        layout.finish_column_resize(Some(20.))?;
        assert!(
            !dir.path()
                .join("library.sqlite3.list-settings")
                .try_exists()?
        );
        Ok(())
    }
}
