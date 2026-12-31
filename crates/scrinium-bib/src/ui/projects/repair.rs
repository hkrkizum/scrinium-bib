//! Inspect selected inputs, then hand one reviewed change to the project store.
use super::{panel::button, *};
use gpui::{Entity, PathPromptOptions, div};
use gpui_kit::component::{
    input::{Input, InputEvent, InputState},
    v_flex,
};
use reference_application::{PdfFilter, SearchFilter, SearchRequest, SearchSort};
use reference_citation::quarto::scan;
use reference_domain::{Author, Reference};
use reference_storage::SqliteStore;
use std::collections::{BTreeMap, BTreeSet};

type Outcome<T> = Result<T, &'static str>;
const CHANGED: &str = "project-changed";

#[derive(Default)]
pub(super) struct Audit {
    pub(super) positions: usize,
    pub(super) sites: BTreeMap<String, Vec<String>>,
    pub(super) missing: BTreeSet<String>,
    keys: Vec<String>,
    stale: BTreeSet<String>,
    complete: bool,
    wildcard: bool,
    plan: store::Repairs,
}

impl Audit {
    pub(super) fn inputs_current(&self) -> bool {
        self.plan
            .inputs
            .iter()
            .all(|(f, d)| store::fingerprint(f).as_ref() == Ok(d))
    }

    pub(super) fn can_remove(&self, key: &str) -> bool {
        !self.wildcard
            && !self.sites.contains_key(key)
            && (self.complete || self.plan.inputs.is_empty())
    }

    pub(super) fn quarto(
        &mut self,
        files: &[PathBuf],
        keys: &[String],
        path: &Path,
    ) -> Outcome<()> {
        for file in files {
            let file = file.canonicalize().map_err(|_| CHANGED)?;
            self.plan
                .inputs
                .push((file.clone(), store::fingerprint(&file)?));
        }
        let report = scan::check_project(files, keys, path);
        self.positions = report.positions;
        self.complete =
            report.complete() && report.bibliography == scan::BibliographyStatus::Confirmed;
        self.wildcard = report.all;
        self.missing.extend(report.missing);
        for item in report.occurrences {
            let title = item.file.file_name().unwrap_or_default().to_string_lossy();
            self.sites.entry(item.key).or_default().push(format!(
                "{}{} {}",
                title,
                if item.nocite { " (nocite)" } else { "" },
                item.line
            ));
        }
        if !self.inputs_current() {
            return Err(CHANGED);
        }
        Ok(())
    }

    fn inspect(db: &Path, p: &store::Project, files: &[PathBuf]) -> Outcome<Self> {
        p.verify_output()?;
        p.verify_filter()?;
        let mut audit = Self {
            stale: p.stale_keys(db)?.into_iter().collect(),
            ..Self::default()
        };
        if p.is_manuscript() {
            audit
                .plan
                .inputs
                .push((p.path.clone(), store::fingerprint(&p.path)?));
            let (draft, paragraphs) =
                reference_word_docx::draft::Draft::preview_with(&p.path, &p.syntax)
                    .map_err(|_| "project-document-unsupported")?;
            audit.complete = paragraphs.iter().all(|p| p.issues.is_empty());
            audit.positions = draft.sites().len();
            for (i, para) in paragraphs.iter().enumerate() {
                for (range, n) in &para.sites {
                    let snippet = para
                        .text
                        .get(..range.start)
                        .ok_or(CHANGED)?
                        .chars()
                        .rev()
                        .take(16)
                        .collect::<Vec<_>>()
                        .into_iter()
                        .rev()
                        .collect::<String>();
                    for key in &draft.sites().get(*n).ok_or(CHANGED)?.keys {
                        audit.sites.entry(key.clone()).or_default().push(format!(
                            "{} {}  {}{}",
                            label("project-syntax-paragraph"),
                            i + 1,
                            snippet,
                            draft.sites()[*n].text
                        ));
                        if !p.keys.contains(key) {
                            audit.missing.insert(key.clone());
                        }
                    }
                }
            }
        } else if !files.is_empty() {
            audit.quarto(files, &p.all_keys(), &p.path)?;
        }
        if !audit.inputs_current() {
            return Err(CHANGED);
        }
        audit.reorder(p);
        Ok(audit)
    }

    pub(super) fn choose(&mut self, key: &str, id: ReferenceId) {
        self.plan.targets.insert(key.to_owned(), Some(id));
    }

    pub(super) fn unresolved(&self) -> usize {
        self.stale
            .union(&self.missing)
            .filter(|key| !self.plan.targets.contains_key(*key))
            .count()
    }

    fn reorder(&mut self, p: &store::Project) {
        self.keys = self
            .stale
            .union(&self.missing)
            .cloned()
            .chain(
                p.keys
                    .iter()
                    .filter(|k| !self.stale.contains(*k) && !self.missing.contains(*k))
                    .cloned(),
            )
            .collect();
    }
}

// A successful write must not be reported as failed if the following
// read-only inspection cannot be completed.
pub(super) fn recheck(db: &Path, project: &store::Project, files: &[PathBuf]) -> &'static str {
    match Audit::inspect(db, project, files) {
        Ok(audit) if audit.unresolved() == 0 && audit.complete => "repair36-checked",
        Ok(audit) if audit.unresolved() == 0 && audit.plan.inputs.is_empty() => {
            "repair36-registration"
        }
        _ => "repair36-incomplete",
    }
}

fn describe(work: &Reference) -> String {
    let b = &work.bibliography;
    let author = match b.authors.first() {
        Some(Author::Organization(name) | Author::Person { family: name, .. }) => name.as_str(),
        None => "",
    };
    format!(
        "{}  {}  {}  {}  {}",
        work.citation_key.as_str(),
        author,
        b.year.map(|n| n.to_string()).unwrap_or_default(),
        b.title,
        b.doi.as_deref().unwrap_or_default()
    )
}

const CHOICES: usize = 50;

// Keep just the ordered IDs until a page is requested. Never discard a whole
// criterion because it produced more matches than fit on the first page.
pub(super) fn search(db: &Path, term: &str) -> Outcome<Vec<ReferenceId>> {
    if term.trim().is_empty() {
        return Err("repair-query");
    }
    let mut ids = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for filter in [
        SearchFilter::CitationKey(term),
        SearchFilter::Doi(term),
        SearchFilter::Pmid(term),
        SearchFilter::TitleContains(term),
        SearchFilter::AuthorContains(term),
    ] {
        let request = SearchRequest {
            filter,
            sort: SearchSort::Registration,
            offset: 0,
            limit: u32::MAX,
            generation: 0,
        };
        match SqliteStore::read_batch_index(db, request, None, PdfFilter::All) {
            Ok(Some(list)) => {
                for id in list.ids {
                    if seen.insert(id) {
                        ids.push(id);
                    }
                }
            }
            Ok(None) => return Err("repair-query"),
            Err(_) => return Err("sync-library"),
        }
    }
    if ids.is_empty() {
        return Err("repair-none");
    }
    Ok(ids)
}

pub(super) fn candidates(db: &Path, ids: &[ReferenceId], page: usize) -> Outcome<Vec<Reference>> {
    let from = page.saturating_mul(CHOICES);
    let slice = ids
        .get(from..ids.len().min(from.saturating_add(CHOICES)))
        .filter(|s| !s.is_empty())
        .ok_or(CHANGED)?;
    SqliteStore::read_selection(db, slice).map_err(|_| CHANGED)
}

struct Panel {
    submission: Option<Submission>,
    owner: Entity<LibraryView>,
    project: store::Project,
    db: PathBuf,
    input: Entity<InputState>,
    audit: Audit,
    filter: &'static str,
    page: usize,
    selected: Option<String>,
    choices: Vec<Reference>,
    matches: Vec<ReferenceId>,
    searched: String,
    current: usize,
    picked: BTreeMap<String, String>,
    busy: bool,
    error: Option<&'static str>,
}

impl LibraryView {
    /// Navigate from a completed merge without changing the copy destination.
    pub(crate) fn open_merge_repair(
        &mut self,
        db: &Path,
        name: &str,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.database != db
            || self.writing.busy()
            || self.writing.review.is_some()
            || !self.can_switch(cx)
            || window.has_active_dialog(cx)
            || !self
                .writing
                .catalog
                .projects
                .iter()
                .any(|p| p.name == name && p.keys.iter().any(|k| k == key))
        {
            return false;
        }
        self.show_project(name, cx);
        window.activate_window();
        self.inspect_citations(window, cx);
        true
    }

    pub(crate) fn audit_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(name) = self.writing.catalog.active.clone() {
            self.show_project(&name, cx);
            self.inspect_citations(window, cx);
        } else {
            self.results.notice = Some("repair-no-project");
            cx.notify();
        }
    }

    pub(super) fn inspect_citations(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(p) = self.writing.displayed().cloned() {
            self.open_audit(p, None, None, window, cx);
        }
    }

    pub(super) fn inspect_submission(
        &self,
        project: store::Project,
        inputs: Submission,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_audit(project, None, Some(inputs), window, cx);
    }

    fn open_audit(
        &self,
        project: store::Project,
        ready: Option<Audit>,
        submission: Option<Submission>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.has_active_dialog(cx) {
            return;
        }
        let owner = cx.entity();
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(label("repair-hint")));
        let title = format!("{}    {}", label("repair-title"), project.name);
        let panel = cx.new(|cx: &mut Context<Panel>| {
            cx.subscribe(&input, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            })
            .detach();
            let mut view = Panel {
                submission,
                owner,
                project,
                db: self.database.clone(),
                input,
                audit: Audit::default(),
                filter: "repair-issues",
                page: 0,
                selected: None,
                choices: vec![],
                matches: vec![],
                searched: String::new(),
                current: 0,
                picked: BTreeMap::new(),
                busy: false,
                error: None,
            };
            if let Some(audit) = ready {
                for key in audit.plan.targets.keys() {
                    view.picked
                        .insert(key.clone(), label("record-match").into());
                }
                view.audit = audit;
                view.filter = "repair-all";
            } else {
                let files = view
                    .submission
                    .as_ref()
                    .map(|s| s.chapters.clone())
                    .unwrap_or_default();
                view.scan(files, cx);
            }
            view
        });
        window.open_dialog(cx, move |dialog, window, _| {
            let guard = panel.clone();
            dialog
                .centered()
                .w(px(f32::from(window.viewport_size().width)
                    .clamp(320., 800.)
                    - 28.))
                .title(title.clone())
                .on_ok(|_, _, _| false)
                .on_cancel(move |_, _, cx| {
                    guard.update(cx, |view, cx| {
                        if view.audit.plan.targets.is_empty()
                            || view.error == Some("repair-unsaved")
                        {
                            return true;
                        }
                        view.error = Some("repair-unsaved");
                        cx.notify();
                        false
                    })
                })
                .child(panel.clone())
        });
    }
}

impl Panel {
    fn scan(&mut self, files: Vec<PathBuf>, cx: &mut Context<Self>) {
        let db = self.db.clone();
        let project = self.project.clone();
        self.busy = true;
        self.error = None;
        self.audit = Audit::default();
        let selection = files.clone();
        cx.spawn(async move |panel, cx| {
            let result = cx
                .background_spawn(async move { Audit::inspect(&db, &project, &files) })
                .await;
            let _ = panel.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(report) => {
                        if let Some(inputs) = &mut this.submission {
                            inputs.chapters = selection;
                        }
                        this.filter = if report.stale.is_empty() && report.missing.is_empty() {
                            "repair-all"
                        } else {
                            "repair-issues"
                        };
                        this.audit = report;
                        this.page = 0;
                    }
                    Err(e) => this.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn browse(&mut self, cx: &mut Context<Self>) {
        let pick = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(label("manuscript-source").into()),
        });
        cx.spawn(async move |panel, cx| {
            if let Ok(Ok(Some(files))) = pick.await {
                let _ = panel.update(cx, |this, cx| {
                    if files.iter().all(|p| {
                        p.extension().is_some_and(|ext| {
                            ["qmd", "yml", "yaml"]
                                .iter()
                                .any(|e| ext.eq_ignore_ascii_case(e))
                        })
                    }) && files.iter().any(|p| {
                        p.extension()
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("qmd"))
                    }) {
                        this.scan(files, cx);
                    } else {
                        this.error = Some("manuscript-invalid");
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn lookup(&mut self, cx: &mut Context<Self>) {
        self.matches.clear();
        self.lookup_page(0, cx);
    }

    fn lookup_page(&mut self, page: usize, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let term = self.input.read(cx).value().trim().to_owned();
        self.searched.clone_from(&term);
        let ids = std::mem::take(&mut self.matches);
        let db = self.db.clone();
        self.busy = true;
        self.choices.clear();
        self.error = None;
        cx.spawn(async move |panel, cx| {
            let result = cx
                .background_spawn(async move {
                    let ids = if ids.is_empty() {
                        search(&db, &term)?
                    } else {
                        ids
                    };
                    let rows = candidates(&db, &ids, page)?;
                    Ok((ids, rows))
                })
                .await;
            let _ = panel.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok((ids, rows)) => {
                        this.choices = rows;
                        this.current = page;
                        this.matches = ids;
                    }
                    Err(e) => this.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let main = self.owner.read(cx);
        if main.writing.displayed() != Some(&self.project)
            || main.writing.busy()
            || main.database != self.db
        {
            self.error = Some(CHANGED);
            cx.notify();
            return;
        }
        let change = store::Change::Repair(self.audit.plan.clone());
        let project = self.project.clone();
        let db = self.db.clone();
        self.busy = true;
        self.error = None;
        cx.notify();
        let job = cx.background_spawn(async move { store::preview(&db, &project, change) });
        cx.spawn_in(window, async move |panel, cx| {
            let result = job.await;
            let _ = panel.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Err(error) => this.error = Some(error),
                    Ok(review) => {
                        let main = this.owner.read(cx);
                        if main.writing.displayed() != Some(&this.project)
                            || main.writing.busy()
                            || main.database != this.db
                        {
                            this.error = Some(CHANGED);
                        } else {
                            this.owner.update(cx, |main, cx| {
                                main.writing.review = Some((review, this.submission.take()));
                                cx.notify();
                            });
                            window.close_dialog(cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn filtered(&self, key: &str) -> bool {
        match self.filter {
            "repair-issues" => self.audit.missing.contains(key) || self.audit.stale.contains(key),
            "manuscript-cited" => self.audit.sites.contains_key(key),
            "manuscript-unused" => self.audit.complete && self.audit.can_remove(key),
            "repair-plan" => self.audit.plan.targets.contains_key(key),
            _ => true,
        }
    }
}

impl Render for Panel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let plan = &self.audit.plan;
        let blocked = self.busy || self.project.stage == store::Stage::Archived;
        let chosen = self.selected.is_some();
        let mut controls = h_flex().flex_wrap().gap_1();
        let mut body = v_flex()
            .id("repair-rows")
            .gap_2()
            .overflow_y_scroll()
            .h(px(
                (f32::from(window.viewport_size().height) - 370.).clamp(120., 360.)
            ));
        if let Some(selected) = self.selected.clone() {
            controls = controls
                .child(div().flex_1().min_w_0().child(Input::new(&self.input)))
                .child(
                    button("repair-search")
                        .disabled(self.busy)
                        .on_click(cx.listener(|this, _, _, cx| this.lookup(cx))),
                );
            let blocked = blocked || self.searched != self.input.read(cx).value().trim();
            let pages = self.matches.len().div_ceil(CHOICES);
            let page = self.current;
            if pages > 1 {
                controls = controls
                    .child(
                        button("project-prev")
                            .disabled(page == 0 || blocked)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.lookup_page(page.saturating_sub(1), cx)
                            })),
                    )
                    .child(format!("{}/{}", page + 1, pages))
                    .child(
                        button("project-next")
                            .disabled(page + 1 >= pages || blocked)
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.lookup_page(page + 1, cx)),
                            ),
                    );
            }
            body = body.child(format!(
                "{}   {}   {} {}",
                label("repair-target"),
                selected,
                self.matches.len(),
                label("style-count")
            ));
            let permanent = reference_domain::citation_token(&selected).is_some();
            if permanent {
                body = body.child(div().child(label("repair-permanent")));
            }
            for (i, row) in self.choices.iter().enumerate() {
                let key = selected.clone();
                let id = row.id;
                let caption = describe(row);
                body = body.child(
                    h_flex()
                        .flex_none()
                        .gap_2()
                        .child(div().min_w_0().flex_1().child(caption.clone()))
                        .child(
                            Button::new(("assign", i))
                                .small()
                                .label(label("repair-assign"))
                                .disabled(
                                    blocked
                                        || (permanent
                                            && row.citation_key.public_id()
                                                != Some(selected.as_str())),
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.audit.choose(&key, id);
                                    this.picked.insert(key.clone(), caption.clone());
                                    this.selected = None;
                                    this.error = None;
                                    cx.notify();
                                })),
                        ),
                );
            }
        } else {
            for key in [
                "repair-issues",
                "manuscript-cited",
                "manuscript-unused",
                "repair-plan",
                "repair-all",
            ] {
                controls = controls.child(
                    button(key)
                        .when(key == self.filter, |b| b.primary())
                        .disabled(self.busy)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.filter = key;
                            this.page = 0;
                            cx.notify();
                        })),
                );
            }
            let rows = self
                .audit
                .keys
                .iter()
                .filter(|k| self.filtered(k))
                .collect::<Vec<_>>();
            if rows.is_empty() && !self.busy {
                body = body.child(label("repair-empty"));
            }
            let pages = rows.len().div_ceil(24);
            let page = self.page.min(pages.saturating_sub(1));
            for (i, key) in rows.into_iter().enumerate().skip(page * 24).take(24) {
                let status = if self.audit.stale.contains(key) {
                    "repair-stale"
                } else if self.audit.missing.contains(key) {
                    "manuscript-unknown"
                } else {
                    "project-tab"
                };
                let locations = self.audit.sites.get(key);
                let display = locations.map_or_else(
                    || key.clone(),
                    |v| {
                        format!(
                            "{}  ({})  {}",
                            key,
                            v.len(),
                            v.iter().take(4).cloned().collect::<Vec<_>>().join(" / ")
                        )
                    },
                );
                let remove = key.clone();
                let clear = key.clone();
                let current = key.clone();
                let mut row = h_flex().gap_1().flex_wrap().child(
                    Button::new(("change-binding", i))
                        .small()
                        .outline()
                        .label(label("repair-find"))
                        .disabled(blocked)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.input.update(cx, |input, cx| {
                                input.set_value(current.clone(), window, cx)
                            });
                            this.selected = Some(current.clone());
                            this.lookup(cx);
                        })),
                );
                if self.audit.can_remove(key) && self.project.keys.contains(key) {
                    row = row.child(
                        Button::new(("drop-key", i))
                            .small()
                            .ghost()
                            .label(label("project-remove"))
                            .disabled(blocked)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.audit.plan.targets.insert(remove.clone(), None);
                                this.picked
                                    .insert(remove.clone(), label("project-remove").into());
                                cx.notify();
                            })),
                    );
                }
                if plan.targets.contains_key(key) {
                    row = row.child(
                        Button::new(("undo-key", i))
                            .small()
                            .ghost()
                            .label(label("repair-reset"))
                            .disabled(blocked)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.audit.plan.targets.remove(&clear);
                                this.picked.remove(&clear);
                                cx.notify();
                            })),
                    );
                }
                body = body.child(
                    v_flex()
                        .flex_none()
                        .gap_1()
                        .child(format!("{}   {}", label(status), display))
                        .when_some(self.picked.get(key), |d, text| {
                            d.child(format!("-> {text}"))
                        })
                        .child(row),
                );
            }
            if pages > 1 {
                controls = controls
                    .child(
                        button("project-prev")
                            .disabled(page == 0)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.page = page.saturating_sub(1);
                                cx.notify();
                            })),
                    )
                    .child(format!("{}/{}", page + 1, pages))
                    .child(button("project-next").disabled(page + 1 >= pages).on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.page = page + 1;
                            cx.notify();
                        }),
                    ));
            }
        }
        let a = &self.audit;
        let summary = format!(
            "{} {}    {} {}    {} {}    {} {}",
            label("repair-issues"),
            a.unresolved(),
            label("repair-positions"),
            a.positions,
            label("repair-mentions"),
            a.sites.values().map(Vec::len).sum::<usize>(),
            label("repair-plan"),
            plan.targets.len()
        );
        v_flex()
            .gap_2()
            .w_full()
            .text_size(px(13.))
            .child(summary)
            .when(!chosen && !self.project.is_manuscript(), |v| {
                v.child(
                    button("manuscript-source")
                        .disabled(self.busy || !plan.targets.is_empty())
                        .on_click(cx.listener(|this, _, _, cx| this.browse(cx))),
                )
            })
            .when(!a.complete && !self.busy, |v| {
                v.child(label(if a.plan.inputs.is_empty() {
                    "repair-no-input"
                } else {
                    "repair-partial"
                }))
            })
            .child(controls)
            .child(body)
            .when(self.busy, |v| v.child(label("manuscript-scan")))
            .when_some(self.error, |v, key| v.child(label(key)))
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .when(!chosen, |v| {
                        v.child(
                            button("repair-review")
                                .primary()
                                .disabled(
                                    blocked
                                        || plan.targets.is_empty()
                                        || a.unresolved() > 0
                                        || (!a.complete && !plan.inputs.is_empty()),
                                )
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.preview(window, cx)),
                                ),
                        )
                    })
                    .child(
                        button(if chosen {
                            "repair-back"
                        } else if self.submission.is_some() && plan.targets.is_empty() {
                            "record-check-again"
                        } else if plan.targets.is_empty() {
                            "manuscript-close"
                        } else {
                            "repair-discard"
                        })
                        .on_click(cx.listener(|this, _, window, cx| {
                            if this.selected.take().is_some() {
                                this.error = None;
                                cx.notify();
                            } else {
                                window.close_dialog(cx);
                                if let Some(inputs) = this.submission.take() {
                                    this.owner.update(cx, |owner, cx| {
                                        if owner.database == this.db {
                                            owner.open_submission(
                                                this.project.clone(),
                                                Some(inputs),
                                                window,
                                                cx,
                                            );
                                        }
                                    });
                                }
                            }
                        })),
                    ),
            )
    }
}

impl LibraryView {
    /// Propose links from an inspected project record. Missing matches are
    /// unresolved choices and can never be translated into a removal request.
    pub(super) fn review_record(
        &mut self,
        project: store::Project,
        source: (PathBuf, String),
        entries: Vec<(String, Option<ReferenceId>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.writing.displayed() != Some(&project) || self.writing.busy() {
            self.results.notice = Some(CHANGED);
            cx.notify();
            return;
        }
        let mut audit = Audit {
            complete: true,
            wildcard: true,
            ..Audit::default()
        };
        audit.plan.inputs.push(source);
        for (key, candidate) in entries {
            if let Some(id) = candidate {
                if !project
                    .keys
                    .iter()
                    .zip(&project.ids)
                    .any(|(k, n)| k == &key && *n == id)
                {
                    audit.plan.targets.insert(key.clone(), Some(id));
                    if !project.keys.contains(&key) {
                        audit.missing.insert(key);
                    }
                }
            } else {
                audit.missing.insert(key);
            }
        }
        audit.reorder(&project);
        self.open_audit(project, Some(audit), None, window, cx);
    }
}

#[test]
fn submission_repair_preserves_both_chapters_and_rejects_a_changed_input()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    crate::ui::document_samples::seed(&db)?;
    let path = dir.path().join("refs.json");
    let catalog = store::create(&db, "Article", &path, Format::CslJson)?;
    let p = catalog.active().ok_or("project")?;
    let chapters = [dir.path().join("one.qmd"), dir.path().join("two.qmd")];
    for (file, key) in chapters.iter().zip(["alias", "other"]) {
        std::fs::write(file, format!("---\nbibliography: refs.json\n---\n[@{key}]"))?;
    }
    let original = std::fs::read(&path)?;
    let mut audit = Audit::default();
    audit.quarto(&chapters, &[], &path)?;
    assert_eq!(audit.unresolved(), 2);
    audit.choose("alias", ReferenceId(1));
    audit.choose("other", ReferenceId(2));
    let review = store::preview(&db, p, store::Change::Repair(audit.plan))?;
    assert_eq!(review.repair_inputs().as_deref(), Some(chapters.as_slice()));
    std::fs::write(&chapters[1], "changed")?;
    assert!(store::apply(&db, &review).is_err());
    assert_eq!(std::fs::read(&path)?, original);
    Ok(())
}
