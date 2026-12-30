use super::*;
use crate::ui::projects::Submission;
use crate::ui::projects::panel::button;
use gpui::{Context, Entity, PathPromptOptions, Window, div, prelude::*, px};
use gpui_kit::component::{
    Disableable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    h_flex,
    input::{Input, InputState},
    v_flex,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Task {
    Check,
    Save,
    Working,
    Compare,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pick {
    New,
    Previous,
    Chapters,
    Output,
}

// Render only a small page, but filter the full comparison, including the
// candidate settings for byte-identical output. Indices refer to the source
// rows and never to the position within a filtered page.
#[derive(Default)]
pub(super) struct Listing {
    rows: Vec<String>,
    matches: Vec<usize>,
    start: usize,
}

impl Listing {
    const PAGE: usize = 10;

    pub(super) fn new(mut options: Vec<String>, report: &str) -> Self {
        options.extend(report.lines().map(str::to_owned));
        Self {
            matches: (0..options.len()).collect(),
            rows: options,
            start: 0,
        }
    }

    pub(super) fn filter(&mut self, text: &str) {
        let query = text.to_lowercase();
        let terms = query.split_whitespace().collect::<Vec<_>>();
        self.matches.clear();
        self.start = 0;
        for (index, row) in self.rows.iter().enumerate() {
            if !terms.is_empty() {
                let text = row.to_lowercase();
                if !terms.iter().all(|term| text.contains(term)) {
                    continue;
                }
            }
            self.matches.push(index);
        }
    }

    pub(super) fn count(&self) -> usize {
        self.matches.len()
    }

    pub(super) fn visible(&self) -> impl Iterator<Item = (usize, &str)> {
        self.matches
            .iter()
            .skip(self.start)
            .take(Self::PAGE)
            .map(|&i| (i, self.rows[i].as_str()))
    }

    pub(super) fn advance(&mut self) -> bool {
        if self.start + Self::PAGE >= self.count() {
            return false;
        }
        self.start += Self::PAGE;
        true
    }
}

struct Dialog {
    output: Option<PathBuf>,
    owner: Entity<LibraryView>,
    project: store::Project,
    file: Entity<InputState>,
    query: Entity<InputState>,
    listing: Listing,
    choices: Vec<receipts::Choice>,
    selected: Option<receipts::Choice>,
    chapters: Vec<PathBuf>,
    hide_names: bool,
    busy: bool,
    status: String,
    comparison: Option<Comparison>,
}

impl LibraryView {
    pub(in crate::ui::projects) fn record_button(
        &self,
        p: &store::Project,
        disabled: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let project = p.clone();
        button("record-title")
            .disabled(disabled)
            .on_click(cx.listener(move |this, _, w, cx| this.open_record(project.clone(), w, cx)))
    }

    pub(crate) fn check_submission(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(p) = self.writing.catalog.active().cloned() {
            self.show_project(&p.name, cx);
            self.open_record(p, window, cx);
        } else {
            self.results.notice = Some("repair-no-project");
            cx.notify();
        }
    }

    fn open_record(&self, project: store::Project, window: &mut Window, cx: &mut Context<Self>) {
        self.open_submission(project, None, window, cx);
    }

    pub(in crate::ui::projects) fn open_submission(
        &self,
        project: store::Project,
        returning: Option<Submission>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.writing.busy()
            || window.has_active_dialog(cx)
            || self.writing.displayed() != Some(&project)
        {
            return;
        }
        let owner = cx.entity();
        let recheck = returning.is_some();
        let inputs = returning.unwrap_or_default();
        let file = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(inputs.filename)
                .placeholder(label("record-filename"))
        });
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(label("record-filter")));
        let form = cx.new(|cx| {
            cx.subscribe(&query, |this: &mut Dialog, input, event, cx| {
                if matches!(event, gpui_kit::component::input::InputEvent::Change) {
                    this.listing.filter(input.read(cx).value().as_str());
                    cx.notify();
                }
            })
            .detach();
            cx.subscribe(&file, |this: &mut Dialog, _, event, cx| {
                if matches!(event, gpui_kit::component::input::InputEvent::Change) {
                    this.comparison = None;
                    this.listing = Listing::default();
                    this.status.clear();
                    cx.notify();
                }
            })
            .detach();
            Dialog {
                output: inputs.output,
                owner,
                project: project.clone(),
                file,
                query,
                listing: Listing::default(),
                choices: Vec::new(),
                selected: None,
                chapters: inputs.chapters,
                hide_names: inputs.hide_names,
                busy: false,
                status: String::new(),
                comparison: None,
            }
        });
        if recheck {
            // Reading the owner is only safe after its update returns.
            let pending = form.downgrade();
            window.defer(cx, move |_, cx| {
                let _ = pending.update(cx, |this, cx| this.run(Task::Check, cx));
            });
        }
        window.open_dialog(cx, move |dialog, window, _| {
            let check = form.clone();
            dialog
                .title(label("record-title"))
                .centered()
                .w(px(f32::from(window.viewport_size().width)
                    .clamp(330., 650.)
                    - 26.))
                .on_ok(move |_, _, cx| {
                    check.update(cx, |this, cx| this.run(Task::Check, cx));
                    false
                })
                .child(form.clone())
        });
    }
}

impl Dialog {
    fn pick(&mut self, pick: Pick, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.comparison = None;
        self.listing = Listing::default();
        self.status.clear();
        cx.notify();
        if pick == Pick::New {
            let folder = self.project.path.parent().unwrap_or(Path::new("."));
            let picker = cx.prompt_for_new_path(folder, Some("scrinium-project.json"));
            cx.spawn_in(window, async move |view, cx| {
                let choice = picker.await;
                let _ = view.update_in(cx, |this, window, cx| {
                    this.busy = false;
                    match choice {
                        Ok(Ok(Some(path))) => this.select_file(path, window, cx),
                        Ok(Ok(None)) => {}
                        _ => this.status = label("record-filename").into(),
                    }
                    cx.notify();
                });
            })
            .detach();
            return;
        }
        let chapters = pick == Pick::Chapters;
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: chapters,
            prompt: Some(
                label(if chapters {
                    "manuscript-source"
                } else if pick == Pick::Output {
                    "record-output"
                } else {
                    "record-load"
                })
                .into(),
            ),
        });
        cx.spawn_in(window, async move |view, cx| {
            let choice = picker.await;
            let _ = view.update_in(cx, |this, window, cx| {
                this.busy = false;
                match choice {
                    Ok(Ok(Some(paths))) if chapters => this.chapters = paths,
                    Ok(Ok(Some(mut paths))) if paths.len() == 1 => {
                        if pick == Pick::Output {
                            this.output = paths.pop();
                            this.selected = None;
                        } else {
                            this.select_file(paths.remove(0), window, cx)
                        }
                    }
                    Ok(Ok(None)) => {}
                    _ => this.status = label("record-filename").into(),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn select_file(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(s) = path.to_str() {
            self.file
                .update(cx, |f, cx| f.set_value(s.to_owned(), window, cx));
        } else {
            self.status = label(BAD).into();
        }
    }

    fn run(&mut self, task: Task, cx: &mut Context<Self>) {
        if self.busy || self.file.read(cx).is_composing() {
            return;
        }
        let path = PathBuf::from(self.file.read(cx).value().as_str().trim());
        let main = self.owner.read(cx);
        if main.writing.displayed() != Some(&self.project) || main.writing.busy() {
            self.status = label(CHANGED).into();
            cx.notify();
            return;
        }
        let db = main.database.clone();
        let prefs = &main.prefs.library;
        let style = Style {
            id: prefs.style_id.clone(),
            revision: prefs.style_revision.clone(),
            locale: prefs.style_locale.clone(),
        };
        let p = self.project.clone();
        let files = self.chapters.clone();
        self.busy = true;
        self.status.clear();
        self.comparison = None;
        self.listing = Listing::default();
        cx.notify();
        let output = self.output.clone();
        let selected = self.selected.clone();
        let hide_names = self.hide_names;
        let job = cx.background_spawn(async move {
            let mut snapshot = capture(&db, &p, style, &files, task != Task::Save)?;
            if let Some(file) = output {
                snapshot.associate(&evidence::receipts(), &file)?;
            }
            if let Some(choice) = selected {
                choice.apply(&mut snapshot)?;
            }
            if hide_names {
                snapshot.hide_chapter_names()?;
            }
            let mut status = snapshot.summary();
            let choices = snapshot.choices()?;
            let options = choices.iter().map(receipts::Choice::caption).collect();
            match task {
                Task::Save | Task::Working => {
                    if task == Task::Save && snapshot.positions.is_none() {
                        return Err("record-required");
                    }
                    snapshot.evidence.working = task == Task::Working;
                    snapshot.save(&path)?;
                    status = format!(
                        "{}\n{status}",
                        label(if task == Task::Working {
                            "record-stored"
                        } else {
                            "record-saved"
                        })
                    );
                }
                Task::Check => {}
                Task::Compare => {
                    let mut result = compare(&db, &p, &snapshot, &path)?;
                    let listing = Listing::new(options, &std::mem::take(&mut result.report));
                    return Ok((status, Some(result), listing, choices));
                }
            }
            Ok((status, None, Listing::new(options, ""), choices))
        });
        cx.spawn(async move |view, cx| {
            let result = job.await;
            let _ = view.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Err(key) => {
                        this.status = label(key).into();
                        this.choices.clear();
                        if matches!(key, "record-stale-choice" | "record-output-error" | CHANGED) {
                            this.selected = None;
                        }
                    }
                    Ok((message, report, mut listing, choices)) => {
                        this.choices = choices;
                        listing.filter(this.query.read(cx).value().as_str());
                        this.listing = listing;
                        this.status = message;
                        this.comparison = report;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn select_edition(&mut self, choice: Option<receipts::Choice>, cx: &mut Context<Self>) {
        if self.busy || self.file.read(cx).is_composing() {
            return;
        }
        self.selected = choice;
        self.run(
            if self.comparison.is_some() {
                Task::Compare
            } else {
                Task::Check
            },
            cx,
        );
    }

    fn results(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let start = self.listing.start;
        let hits = self.listing.count();
        let total = self.listing.rows.len();
        let count = label("record-showing")
            .replace("{hits}", &hits.to_string())
            .replace("{total}", &total.to_string());
        let page = format!(
            "{} / {}",
            start / Listing::PAGE + 1,
            hits.div_ceil(Listing::PAGE)
        );
        v_flex()
            .gap_1()
            .child(Input::new(&self.query).disabled(self.busy))
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(count)
                    .when(hits > Listing::PAGE, |row| {
                        row.child(button("record-previous").disabled(start == 0).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.listing.start =
                                    this.listing.start.saturating_sub(Listing::PAGE);
                                cx.notify();
                            }),
                        ))
                        .child(page)
                        .child(
                            button("record-next")
                                .disabled(start + Listing::PAGE >= hits)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.listing.advance();
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .children(self.listing.visible().filter_map(|(index, line)| {
                let choice = self.choices.get(index)?.clone();
                Some(
                    h_flex()
                        .gap_2()
                        .child(
                            Button::new(("record-pick-edition", index))
                                .small()
                                .outline()
                                .label(label("record-choose"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.select_edition(Some(choice.clone()), cx)
                                })),
                        )
                        .child(div().flex_1().min_w_0().child(line.to_owned())),
                )
            }))
            .child(gpui_kit::base::SelectableText::new(
                "record-page",
                self.listing
                    .visible()
                    .filter(|(i, _)| *i >= self.choices.len())
                    .map(|(_, s)| s)
                    .collect::<Vec<_>>()
                    .join("\n"),
            ))
    }

    fn review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.owner.read(cx).writing.displayed() != Some(&self.project) {
            return;
        }
        let Some(review) = self.comparison.take() else {
            return;
        };
        window.close_dialog(cx);
        self.owner.update(cx, |main, cx| {
            main.review_record(
                self.project.clone(),
                (review.path, review.seal),
                review.candidates,
                window,
                cx,
            )
        });
    }
}

impl Render for Dialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let enabled = self
            .comparison
            .as_ref()
            .is_some_and(|r| !r.candidates.is_empty());
        v_flex()
            .w_full()
            .text_size(px(14.))
            .gap_2()
            .child(
                div()
                    .id("record-summary")
                    .max_h(px(f32::from(window.viewport_size().height) * 0.28))
                    .overflow_y_scroll()
                    .child(
                        v_flex()
                            .w_full()
                            .gap_1()
                            .child(self.project.name.clone())
                            .when(self.status.is_empty(), |v| {
                                v.child(label("record-info"))
                                    .child(label("record-location"))
                                    .child(label("record-privacy"))
                            })
                            .when(!self.status.is_empty(), |v| {
                                v.child(gpui_kit::base::SelectableText::new(
                                    "record-diff",
                                    self.status.clone(),
                                ))
                            })
                            .when(!self.listing.rows.is_empty(), |v| v.child(self.results(cx))),
                    ),
            )
            .when(!self.project.is_manuscript(), |v| {
                v.child(
                    h_flex()
                        .gap_1()
                        .flex_wrap()
                        .child(button("manuscript-source").disabled(self.busy).on_click(
                            cx.listener(|this, _, w, cx| this.pick(Pick::Chapters, w, cx)),
                        ))
                        .child(format!(
                            "{}  {}",
                            label("record-selected"),
                            self.chapters.len()
                        ))
                        .child(
                            Checkbox::new("record-hide-names")
                                .label(label("record-hide-names"))
                                .checked(self.hide_names)
                                .disabled(self.busy)
                                .on_change(cx.listener(|this, value, _, cx| {
                                    this.hide_names = *value;
                                    this.status.clear();
                                    this.comparison = None;
                                    this.listing = Listing::default();
                                    cx.notify();
                                })),
                        ),
                )
            })
            .child(
                h_flex()
                    .gap_1()
                    .flex_wrap()
                    .child(
                        button("record-output")
                            .disabled(self.busy)
                            .on_click(cx.listener(|this, _, w, cx| this.pick(Pick::Output, w, cx))),
                    )
                    .when_some(self.output.as_ref(), |v, path| {
                        v.when(self.selected.is_some(), |row| {
                            row.child(button("record-clear-edition").disabled(self.busy).on_click(
                                cx.listener(|this, _, _, cx| this.select_edition(None, cx)),
                            ))
                        })
                        .child(basename(path).unwrap_or_default())
                        .child(
                            button("record-detach")
                                .disabled(self.busy)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.output = None;
                                    this.selected = None;
                                    this.status.clear();
                                    this.comparison = None;
                                    this.listing = Listing::default();
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .child(
                h_flex()
                    .gap_1()
                    .flex_wrap()
                    .child(
                        button(if self.status.is_empty() {
                            "record-verify"
                        } else {
                            "record-check-again"
                        })
                        .primary()
                        .disabled(self.busy)
                        .on_click(cx.listener(|this, _, _, cx| this.run(Task::Check, cx))),
                    )
                    .child(
                        button("record-open-repair")
                            .disabled(self.busy)
                            .on_click(cx.listener(|this, _, window, cx| {
                                let main = this.owner.read(cx);
                                if main.writing.displayed() == Some(&this.project)
                                    && !main.writing.busy()
                                {
                                    let inputs = Submission {
                                        chapters: this.chapters.clone(),
                                        output: this.output.clone(),
                                        hide_names: this.hide_names,
                                        filename: this.file.read(cx).value().to_string(),
                                    };
                                    window.close_dialog(cx);
                                    this.owner.update(cx, |main, cx| {
                                        main.inspect_submission(
                                            this.project.clone(),
                                            inputs,
                                            window,
                                            cx,
                                        )
                                    });
                                }
                            })),
                    ),
            )
            .child(Input::new(&self.file).disabled(self.busy))
            .child(
                h_flex()
                    .gap_1()
                    .flex_wrap()
                    .child(
                        button("record-new")
                            .disabled(self.busy)
                            .on_click(cx.listener(|this, _, w, cx| this.pick(Pick::New, w, cx))),
                    )
                    .child(
                        button("record-open").disabled(self.busy).on_click(
                            cx.listener(|this, _, w, cx| this.pick(Pick::Previous, w, cx)),
                        ),
                    ),
            )
            .child(
                h_flex()
                    .gap_1()
                    .flex_wrap()
                    .child(
                        button("record-save")
                            .disabled(self.busy)
                            .on_click(cx.listener(|this, _, _, cx| this.run(Task::Save, cx))),
                    )
                    .child(
                        button("record-working")
                            .disabled(self.busy)
                            .on_click(cx.listener(|this, _, _, cx| this.run(Task::Working, cx))),
                    )
                    .child(
                        button("record-load")
                            .disabled(self.busy)
                            .on_click(cx.listener(|this, _, _, cx| this.run(Task::Compare, cx))),
                    ),
            )
            .child(
                h_flex()
                    .gap_1()
                    .flex_wrap()
                    .when(self.busy, |v| v.child(label("record-busy")))
                    .when(enabled, |v| {
                        v.child(
                            button("record-plan")
                                .primary()
                                .on_click(cx.listener(|this, _, w, cx| this.review(w, cx))),
                        )
                    })
                    .child(button("manuscript-close").on_click(|_, w, cx| w.close_dialog(cx))),
            )
    }
}
