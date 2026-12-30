//! Compare explicitly selected manuscripts to a snapshot of one project.
use super::{LibraryView, label, store, style_clipboard};
use crate::ui::theme::{ACCENT, ERROR, TINT, rgb};
use gpui::{Context, Div, Entity, PathPromptOptions, Window, div, prelude::*, px, uniform_list};
use gpui_kit::component::{
    Disableable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{InputEvent, Textarea, TextareaState},
    tooltip::Tooltip,
    v_flex,
};
use reference_citation::quarto::scan;
use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    ops::Range,
    path::{Path, PathBuf},
};
use time::OffsetDateTime;

fn paths(root: &Path, value: &str) -> Option<Vec<PathBuf>> {
    let mut chapters = false;
    let mut result = Vec::new();
    let mut seen = HashSet::new();
    for line in value.lines().map(str::trim).filter(|s| !s.is_empty()) {
        if line.contains(char::is_control) {
            return None;
        }
        let path = root.join(line);
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "qmd" => chapters = true,
            "yml" | "yaml" => {}
            _ => return None,
        }
        if seen.insert(path.clone()) {
            result.push(path);
        }
    }
    chapters.then_some(result)
}

struct Row {
    kind: &'static str,
    key: String,
    location: String,
    file: Option<PathBuf>,
}

struct Snapshot {
    rows: Vec<Row>,
    cited: usize,
    positions: usize,
    distinct: usize,
    complete: bool,
    bibliography: scan::BibliographyStatus,
    missing: usize,
    uncited: Option<usize>,
    forced: usize,
    all: bool,
    checked: OffsetDateTime,
}

impl Snapshot {
    fn new(report: scan::Report) -> Self {
        let complete = report.complete();
        let checked = report.bibliography != scan::BibliographyStatus::Unresolved;
        let uncited = (complete && checked).then_some(report.uncited.len());
        let mut rows = Vec::new();
        let mut declared = HashSet::new();
        for decl in &report.declarations {
            declared.insert(decl.source.as_path());
            let kind = match decl.target.as_ref() {
                None => "manuscript-unsupported",
                Some(target) if Some(target) == report.expected.as_ref() => "manuscript-matches",
                _ => "manuscript-different",
            };
            let target = decl.target.as_deref().map_or_else(
                || label("manuscript-no-target").to_owned(),
                |path| path.display().to_string(),
            );
            rows.push(Row {
                kind,
                key: String::new(),
                location: format!(
                    "{} {}   {}",
                    decl.source
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy(),
                    label("manuscript-line").replace("{line}", &decl.line.to_string()),
                    target
                ),
                file: Some(decl.source.clone()),
            });
        }
        for file in report.unverified {
            if !declared.contains(file.as_path()) && !report.incomplete.contains(&file) {
                rows.push(Row {
                    kind: "manuscript-unspecified",
                    key: String::new(),
                    location: file.display().to_string(),
                    file: Some(file),
                });
            }
        }
        for file in report.incomplete {
            rows.push(Row {
                kind: "manuscript-omitted",
                key: String::new(),
                location: report.interrupted.get(&file).map_or_else(
                    || file.display().to_string(),
                    |line| {
                        format!(
                            "{}   {}",
                            label("manuscript-line").replace("{line}", &line.to_string()),
                            file.display()
                        )
                    },
                ),
                file: Some(file),
            });
        }
        let mut counts = HashMap::new();
        let mut cited = 0;
        for hit in &report.occurrences {
            if !hit.nocite {
                cited += 1;
                *counts.entry(hit.key.as_str()).or_insert(0usize) += 1;
            }
        }
        let missing: HashSet<_> = report.missing.iter().collect();
        let mut present = Vec::new();
        for hit in &report.occurrences {
            let absent = missing.contains(&hit.key);
            let kind = match (absent, hit.nocite) {
                (true, _) => "manuscript-unknown",
                (_, true) => "manuscript-nocite",
                _ => "manuscript-cited",
            };
            let usage = if hit.nocite {
                "nocite".to_owned()
            } else {
                format!("{}{}", counts[hit.key.as_str()], label("manuscript-times"))
            };
            let row = Row {
                kind,
                key: hit.key.clone(),
                location: format!(
                    "{usage}   {}   {}",
                    label("manuscript-line").replace("{line}", &hit.line.to_string()),
                    hit.file.file_name().unwrap_or_default().to_string_lossy()
                ),
                file: Some(hit.file.clone()),
            };
            if absent {
                rows.push(row);
            } else {
                present.push(row);
            }
        }
        rows.extend(report.uncited.into_iter().map(|key| Row {
            kind: "manuscript-unused",
            key,
            location: String::new(),
            file: None,
        }));
        rows.extend(present);
        Self {
            rows,
            cited,
            positions: report.positions,
            distinct: counts.len(),
            complete,
            bibliography: report.bibliography,
            missing: missing.len(),
            uncited,
            forced: report.occurrences.len() - cited,
            all: report.all,
            checked: OffsetDateTime::now_utc(),
        }
    }

    fn summary(&self) -> String {
        let time = self.checked;
        format!(
            "{} {} {:02}:{:02}:{:02} UTC    {}    {}    {}\n{} {}    {} {}    {} {}    {} {}    {} {}    {} {}",
            label("manuscript-time"),
            time.date(),
            time.hour(),
            time.minute(),
            time.second(),
            label(if self.complete {
                "manuscript-scanned"
            } else {
                "manuscript-incomplete"
            }),
            label(
                if self.bibliography == scan::BibliographyStatus::Confirmed {
                    "manuscript-confirmed"
                } else {
                    "manuscript-unverified"
                }
            ),
            label("manuscript-unrendered"),
            label("manuscript-positions"),
            self.positions,
            label("manuscript-occurrences"),
            self.cited,
            label("manuscript-distinct"),
            self.distinct,
            label("manuscript-nocite"),
            if self.all {
                "*".to_owned()
            } else {
                self.forced.to_string()
            },
            label("manuscript-unknown"),
            self.missing,
            label("manuscript-unused"),
            self.uncited.map_or_else(|| "-".into(), |n| n.to_string()),
        )
    }

    fn row(&self, index: usize) -> Option<Div> {
        let row = self.rows.get(index)?;
        let key = row.key.clone();
        let warning = matches!(
            row.kind,
            "manuscript-unknown"
                | "manuscript-omitted"
                | "manuscript-unsupported"
                | "manuscript-different"
                | "manuscript-unspecified"
        );
        Some(
            h_flex()
                .w_full()
                .gap_2()
                .h(px(34.))
                .child(
                    div()
                        .w(px(95.))
                        .text_color(rgb(if warning { ERROR } else { ACCENT }))
                        .child(label(row.kind)),
                )
                .when(!key.is_empty(), |line| {
                    line.child(
                        Button::new(("manuscript-copy", index))
                            .small()
                            .outline()
                            .tooltip(format!("{}  {}", label("copy-key"), key))
                            .child(div().w(px(148.)).truncate().child(key.clone()))
                            .on_click(move |_, window, cx| {
                                style_clipboard::plain(key.clone(), cx);
                                window.push_notification(
                                    crate::ui::feedback::Toast::success(label(
                                        "manuscript-key-copied",
                                    ))
                                    .id::<super::ProjectCopy>(),
                                    cx,
                                );
                            }),
                    )
                })
                .when_some(row.file.as_ref(), |line, file| {
                    let path = format!("{}\n{}", file.display(), row.location);
                    line.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(row.location.clone())
                            .id(("manuscript-location", index))
                            .tooltip(move |window, cx| {
                                Tooltip::new(path.clone()).build(window, cx)
                            }),
                    )
                }),
        )
    }
}

struct Panel {
    db: PathBuf,
    project: store::Project,
    input: Entity<TextareaState>,
    busy: bool,
    error: Option<&'static str>,
    result: Option<Snapshot>,
}

impl LibraryView {
    /// Open a read-only source comparison for the displayed project.
    pub(super) fn check_manuscript(
        &self,
        project: &store::Project,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.has_active_dialog(cx) {
            return;
        }
        let input =
            cx.new(|cx| TextareaState::new(window, cx).placeholder(label("manuscript-hint")));
        let panel = cx.new(|cx: &mut Context<Panel>| {
            cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.error = None;
                    this.result = None;
                    cx.notify();
                }
            })
            .detach();
            Panel {
                db: self.database.clone(),
                project: project.clone(),
                input: input.clone(),
                busy: false,
                error: None,
                result: None,
            }
        });
        let first = Cell::new(true);
        let title = format!("{}   {}", label("manuscript-check"), project.name);
        window.open_dialog(cx, move |dialog, window, cx| {
            if first.replace(false) {
                input.update(cx, |field, cx| field.focus(window, cx));
            }
            dialog
                .centered()
                .title(title.clone())
                .w(px(770.))
                .child(panel.clone())
        });
    }
}

impl Panel {
    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let pick = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(label("manuscript-source").into()),
        });
        self.busy = true;
        self.error = None;
        cx.notify();
        cx.spawn_in(window, async move |view, cx| {
            let reply = pick.await;
            // A dismissed dialog cannot accept a file selection.
            let _ = view.update_in(cx, |this, window, cx| {
                this.busy = false;
                match reply {
                    Ok(Ok(Some(files))) => {
                        let Some(lines) = files
                            .iter()
                            .map(|p| p.to_str().filter(|s| !s.contains(char::is_control)))
                            .collect::<Option<Vec<_>>>()
                        else {
                            this.error = Some("manuscript-invalid");
                            cx.notify();
                            return;
                        };
                        let value = lines.join("\n");
                        this.input
                            .update(cx, |field, cx| field.set_value(value, window, cx));
                    }
                    Ok(Ok(None)) => {}
                    _ => this.error = Some("manuscript-picker-error"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.input.read(cx).is_composing() {
            return;
        }
        let root = self.project.path.parent().unwrap_or(Path::new("."));
        let Some(paths) = paths(root, &self.input.read(cx).value()) else {
            self.error = Some("manuscript-invalid");
            cx.notify();
            return;
        };
        self.busy = true;
        self.error = None;
        self.result = None;
        cx.notify();
        let db = self.db.clone();
        let project = self.project.clone();
        let job = cx.background_spawn(async move {
            let report = scan::check_project(&paths, &project.all_keys(), &project.path);
            if !store::load(&db)?.projects.contains(&project) {
                return Err("project-changed");
            }
            project.verify_output()?;
            Ok(Snapshot::new(report))
        });
        cx.spawn(async move |view, cx| {
            let result = job.await;
            // Closing the read-only report invalidates this pending result.
            let _ = view.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(report) => this.result = Some(report),
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for Panel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let input = self.input.read(cx);
        let disabled = self.busy || input.is_composing();
        v_flex()
            .gap_2()
            .w_full()
            .text_size(px(13.))
            .child(label("manuscript-help"))
            .child(
                div()
                    .truncate()
                    .child(self.project.path.display().to_string()),
            )
            .child(
                Textarea::new(&self.input)
                    .aria_label(label("manuscript-inputs"))
                    .readonly(self.busy)
                    .h(px(72.)),
            )
            .child(
                h_flex()
                    .gap_2()
                    .w_full()
                    .child(
                        Button::new("manuscript-source")
                            .small()
                            .outline()
                            .disabled(disabled)
                            .label(label("manuscript-source"))
                            .on_click(cx.listener(|this, _, window, cx| this.browse(window, cx))),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("manuscript-check")
                            .small()
                            .primary()
                            .disabled(disabled || input.value().trim().is_empty())
                            .label(label(if self.busy {
                                "manuscript-scan"
                            } else {
                                "manuscript-check"
                            }))
                            .on_click(cx.listener(|this, _, _, cx| this.start(cx))),
                    )
                    .child(
                        Button::new("manuscript-close")
                            .small()
                            .outline()
                            .label(label("manuscript-close"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
            )
            .when_some(self.error, |panel, message| {
                panel.child(div().text_color(rgb(ERROR)).child(label(message)))
            })
            .when_some(self.result.as_ref(), |panel, report| {
                let list = uniform_list(
                    "manuscript-hits",
                    report.rows.len(),
                    cx.processor(|this, range: Range<usize>, _, _| {
                        range
                            .filter_map(|i| this.result.as_ref()?.row(i))
                            .collect::<Vec<_>>()
                    }),
                )
                .w_full()
                .h((window.viewport_size().height - px(472.)).clamp(px(78.), px(320.)));
                panel
                    .child(
                        div()
                            .bg(rgb(TINT))
                            .p_2()
                            .rounded_md()
                            .child(report.summary()),
                    )
                    .when(report.uncited.is_none(), |p| {
                        p.child(
                            div()
                                .text_color(rgb(ERROR))
                                .child(label("manuscript-partial")),
                        )
                    })
                    .when(report.all, |p| p.child(label("manuscript-all")))
                    .child(list)
            })
            .child(label("manuscript-selected"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrong_bibliography_is_visible_and_suppresses_absence_even_on_complete_scans()
    -> std::io::Result<()> {
        let directory = tempfile::tempdir()?;
        let chapter = directory.path().join("intro.qmd");
        let output = directory.path().join("refs.json");
        std::fs::write(
            &chapter,
            "---\nbibliography: other.json\n---\n[@A; @B] [@A]",
        )?;
        let report = Snapshot::new(scan::check_project(
            &[chapter],
            &["A".into(), "B".into(), "C".into()],
            &output,
        ));
        assert!(report.uncited.is_none());
        assert_eq!(report.rows[0].kind, "manuscript-different");
        assert!(report.rows[0].location.contains("other.json"));
        assert_eq!(report.cited, 3);
        assert_eq!(report.positions, 2);
        assert_eq!(report.distinct, 2);
        Ok(())
    }

    #[test]
    fn manual_selection_keeps_explicit_chapters_and_optional_config_only() {
        let base = Path::new("report");
        let chapters = paths(
            base,
            " one.qmd \n\none.qmd\r\nchapters/two.QMD\n_quarto.yml",
        );
        assert_eq!(
            chapters,
            Some(vec![
                base.join("one.qmd"),
                base.join("chapters/two.QMD"),
                base.join("_quarto.yml")
            ])
        );
        for invalid in [
            "",
            "_quarto.yml",
            "notes.docx",
            "a.qmd\nrefs.json",
            "a\tb.qmd",
        ] {
            assert!(paths(base, invalid).is_none());
        }
    }

    #[test]
    fn a_long_directory_keeps_the_chapter_name_and_line_visible() -> std::io::Result<()> {
        let directory = tempfile::tempdir()?;
        let nested = directory.path().join("folder".repeat(18));
        std::fs::create_dir(&nested)?;
        let file = nested.join("chapter.qmd");
        std::fs::write(&file, "intro\n[@a]")?;
        let result = Snapshot::new(scan::check(&[file], &["a".into()]));
        let row = result.rows.first().ok_or(std::io::ErrorKind::NotFound)?;
        let visible = row.location.chars().take(32).collect::<String>();
        assert!(visible.contains("chapter.qmd"));
        assert!(visible.contains('2'));
        Ok(())
    }

    #[test]
    fn summary_separates_real_mentions_from_nocite_and_suppresses_incomplete_absence()
    -> std::io::Result<()> {
        let directory = tempfile::tempdir()?;
        let file = directory.path().join("one.qmd");
        let missing = directory.path().join("missing.qmd");
        let keys = ["a".into(), "b".into(), "c".into()];
        std::fs::write(&file, "---\nnocite: '@b'\n---\n[@a; @missing]\n-@a\n")?;
        let result = Snapshot::new(scan::check(std::slice::from_ref(&file), &keys));
        assert_eq!(result.cited, 3);
        assert_eq!(result.missing, 1);
        assert_eq!(result.uncited, Some(1));
        assert_eq!(result.forced, 1);
        assert!(
            result
                .rows
                .iter()
                .any(|row| row.kind == "manuscript-unknown"
                    && row.key == "missing"
                    && row.location.contains("one.qmd")
                    && row.location.contains('4'))
        );
        assert!(
            result
                .rows
                .iter()
                .any(|row| row.kind == "manuscript-unused" && row.key == "c")
        );
        let partial = Snapshot::new(scan::check(&[file, missing], &keys));
        assert!(partial.uncited.is_none());
        assert!(partial.rows.iter().any(|row| row.kind == "manuscript-omitted"
            && row.location.contains("missing.qmd")));
        Ok(())
    }
}
