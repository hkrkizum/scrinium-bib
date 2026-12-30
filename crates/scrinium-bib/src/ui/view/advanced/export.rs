//! Export the search expression as a new, plain UTF-8 text file.

use std::{
    io::{self, Write},
    path::{Path, PathBuf},
};

use crate::ui::theme::rgb;
use gpui::{Context, Div, Entity, Window, div, prelude::*, px};
use gpui_kit::component::{
    Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
};

use super::{
    super::{ACCENT, ERROR, MUTED},
    SearchDialog,
};
use crate::ui::label;

const SUGGESTION: &str = "search.txt";

fn write_query(path: &Path, query: &str) -> io::Result<()> {
    // Publish only the complete file. A concurrent creator must win the race.
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(query.as_bytes())?;
    file.as_file().sync_all()?;
    file.persist_noclobber(path).map_err(|err| err.error)?;
    Ok(())
}

fn manual_path(directory: &Path, input: &str) -> Option<PathBuf> {
    if input.trim().is_empty() || input.chars().any(char::is_control) {
        return None;
    }
    Some(directory.join(input))
}

fn retry_path<'a>(directory: &Path, path: &'a Path) -> &'a str {
    let value = if path.is_absolute() {
        path
    } else {
        path.strip_prefix(directory).unwrap_or(path)
    };
    // Never propose a different path using a lossy conversion.
    value.to_str().unwrap_or_default()
}

#[derive(Default)]
enum Phase {
    #[default]
    Idle,
    Choosing,
    Saving,
    Saved,
    Manual(Entity<InputState>, &'static str),
}

/// File picker, manual path and save feedback for one search dialog.
#[derive(Default)]
pub(super) struct Export(Phase);

impl Export {
    pub(super) fn changed(&mut self) {
        if matches!(self.0, Phase::Saved) {
            self.0 = Phase::Idle;
        }
    }

    fn complete(&mut self, saved: &str, current: &str) {
        self.0 = if saved == current {
            Phase::Saved
        } else {
            Phase::Idle
        };
    }

    pub(super) fn button(&self, valid: bool, cx: &Context<SearchDialog>) -> Button {
        Button::new("advanced-export")
            .small()
            .outline()
            .label(label("advanced-export"))
            .disabled(!valid || !matches!(self.0, Phase::Idle | Phase::Saved))
            .on_click(cx.listener(|this, _, window, cx| this.pick_export(window, cx)))
    }

    pub(super) fn status(&self, cx: &Context<SearchDialog>) -> Option<Div> {
        let (key, color) = match &self.0 {
            Phase::Idle => return None,
            Phase::Choosing => ("advanced-export-choosing", MUTED),
            Phase::Saving => ("advanced-export-saving", MUTED),
            Phase::Saved => ("advanced-export-saved", ACCENT),
            Phase::Manual(_, "advanced-export-path") => ("advanced-export-path", MUTED),
            Phase::Manual(_, key) => (*key, ERROR),
        };
        let mut row = h_flex()
            .gap_2()
            .w_full()
            .min_w_0()
            .text_size(px(13.))
            .child(div().text_color(rgb(color)).child(label(key)));
        if let Phase::Manual(input, _) = &self.0 {
            row = row
                .child(
                    div().flex_1().min_w_0().child(
                        Input::new(input)
                            .small()
                            .aria_label(label("advanced-export-path")),
                    ),
                )
                .child(
                    Button::new("advanced-export-save")
                        .small()
                        .primary()
                        .label(label("advanced-export-save"))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.submit_export(window, cx)),
                        ),
                )
                .child(
                    Button::new("advanced-export-cancel")
                        .small()
                        .ghost()
                        .label(label("cancel"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.export = Export::default();
                            cx.notify();
                        })),
                );
        }
        Some(row)
    }
}

impl SearchDialog {
    fn pick_export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.export.0, Phase::Idle | Phase::Saved) {
            return;
        }
        let Some(query) = self.valid_query(cx) else {
            return;
        };
        self.export.0 = Phase::Choosing;
        let pending = cx.prompt_for_new_path(&self.directory, Some(SUGGESTION));
        cx.spawn_in(window, async move |view, cx| {
            let answer = pending.await;
            // Closing the dialog while the picker is pending cancels the export.
            let _ = view.update_in(cx, |this, window, cx| {
                match answer {
                    Ok(Ok(Some(path))) => this.save_export(path, query, window, cx),
                    Ok(Ok(None)) => this.export.0 = Phase::Idle,
                    _ => this.export_path(SUGGESTION, "advanced-export-path", window, cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn export_path(
        &mut self,
        value: &str,
        hint: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let field = cx.new(|cx| InputState::new(window, cx).default_value(value.to_owned()));
        cx.subscribe_in(&field, window, |this, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.submit_export(window, cx);
            }
        })
        .detach();
        field.update(cx, |input, cx| input.focus(window, cx));
        self.export.0 = Phase::Manual(field, hint);
    }

    fn submit_export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Phase::Manual(field, _) = &self.export.0 else {
            return;
        };
        let input = field.read(cx);
        if input.is_composing() {
            return;
        }
        let Some(path) = manual_path(&self.directory, &input.value()) else {
            self.export.0 = Phase::Manual(field.clone(), "advanced-export-invalid");
            cx.notify();
            return;
        };
        let Some(query) = self.valid_query(cx) else {
            self.export.0 = Phase::Manual(field.clone(), "advanced-export-query");
            cx.notify();
            return;
        };
        self.save_export(path, query, window, cx);
        cx.notify();
    }

    fn save_export(
        &mut self,
        path: PathBuf,
        query: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.export.0 = Phase::Saving;
        let task = cx.background_spawn(async move {
            let result = write_query(&path, &query);
            (path, query, result)
        });
        cx.spawn_in(window, async move |view, cx| {
            let (path, query, result) = task.await;
            // The file write can finish after the dialog has closed.
            let _ = view.update_in(cx, |this, window, cx| {
                if let Err(error) = result {
                    let key = match error.kind() {
                        io::ErrorKind::AlreadyExists => "advanced-export-exists",
                        _ => "advanced-export-failed",
                    };
                    let value = retry_path(&this.directory, &path);
                    this.export_path(value, key, window, cx);
                } else {
                    this.export.complete(&query, &this.query.read(cx).value());
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edited_conditions_do_not_inherit_a_previous_export_confirmation() {
        let mut export = Export(Phase::Saving);
        export.complete("year:2025", "year:2026");
        assert!(matches!(export.0, Phase::Idle));
        export.complete("year:2025", "year:2025");
        assert!(matches!(export.0, Phase::Saved));
        export.changed();
        assert!(matches!(export.0, Phase::Idle));
    }

    #[test]
    fn pasting_an_export_reopens_the_same_operators() -> Result<(), Box<dyn std::error::Error>> {
        use super::super::model;
        use crate::services::worker::SearchField;

        let original = r#"title:/(?i)a\/b\d/ AND NOT year:"2024" AND NOT doi:"" AND pmid:"""#;
        let rows = model::initial(SearchField::Advanced, original).ok_or("missing rows")?;
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("search.txt");
        write_query(&path, &model::expression(rows.any, rows.terms))?;
        let saved = std::fs::read_to_string(path)?;
        assert_eq!(saved, original);
        let rows = model::initial(SearchField::Advanced, &saved).ok_or("missing saved rows")?;
        assert_eq!(model::expression(rows.any, rows.terms), original);
        Ok(())
    }

    #[test]
    fn saves_the_exact_utf8_expression_and_preserves_an_existing_file() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let original = "title:\"\u{65e5}\u{672c} art\"\r\nAND year:2005  ";
        let path = directory.path().join("search query.txt");
        write_query(&path, original)?;
        let result = write_query(&path, "different");
        assert_eq!(
            result.err().map(|e| e.kind()),
            Some(io::ErrorKind::AlreadyExists)
        );
        assert_eq!(std::fs::read(&path)?, original.as_bytes());
        assert_eq!(std::fs::read_dir(directory.path())?.count(), 1);
        Ok(())
    }

    #[test]
    fn missing_directory_is_not_created_or_silently_redirected() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("missing").join("search.txt");
        assert!(write_query(&path, "title:example").is_err());
        assert_eq!(std::fs::read_dir(directory.path())?.count(), 0);
        Ok(())
    }

    #[test]
    fn manual_paths_use_the_library_directory_and_keep_absolute_paths() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let base = directory.path().join("library");
        let absolute = directory.path().join("example.txt");
        assert_eq!(
            manual_path(&base, "search.txt"),
            Some(base.join("search.txt"))
        );
        assert_eq!(
            manual_path(&base, &absolute.to_string_lossy()),
            Some(absolute)
        );
        assert_eq!(manual_path(&base, "  "), None);
        assert_eq!(manual_path(&base, "one\ntwo"), None);
        Ok(())
    }

    #[test]
    fn retrying_a_relative_path_does_not_duplicate_the_library_directory() {
        let base = Path::new("local");
        let target = base.join("queries").join("search.txt");
        assert_eq!(manual_path(base, retry_path(base, &target)), Some(target));
    }
}
