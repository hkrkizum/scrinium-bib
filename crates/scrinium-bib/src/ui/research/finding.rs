//! Capture the form and adapt typed search progress and evidence for the viewer.
use super::*;
use crate::services::{
    research::{
        finding::{
            Area, Error as SearchError, Input as SearchInput, Matches, Notice, Progress, Reason,
            Request, Target,
        },
        notes::NoteSource,
    },
    semantic::{self, PdfHit, PdfState},
};
use reference_domain::discovery::Method;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::{Query, Scope, SearchField};
    use crate::services::semantic::literal::paper_match;
    use crate::services::{
        research::{ScopeStamp, notes::find as notes},
        semantic::literal::resolve,
    };
    use reference_application::{PdfFilter, SearchSort};

    #[test]
    fn one_ranked_report_keeps_distinct_pdf_destinations_and_only_one_log_entry() {
        let make = |page: usize, quote: &str| PdfHit {
            work_id: ReferenceId(9),
            title: "Sleep study".into(),
            name: "file.pdf".into(),
            attachment_id: 1,
            sha256: "revision".into(),
            page,
            range: 1..1 + quote.len(),
            quote: quote.into(),
            excerpt: quote.into(),
        };
        let search = |other: usize, quote: &str| {
            let mut out = Matches::default();
            out.ranked(
                Method::Hybrid,
                semantic::Output {
                    rows: vec![semantic::Found {
                        work: ReferenceId(9),
                        title: "Sleep study".into(),
                        text: String::new(),
                        direct: false,
                        lexical: Some(semantic::Evidence {
                            page: Some(make(1, "sleep")),
                            score: 2.,
                            terms: vec!["sleep".into()],
                        }),
                        semantic: Some(semantic::Evidence {
                            page: Some(make(other, quote)),
                            score: 1.,
                            terms: vec![],
                        }),
                    }],
                    files: vec![],
                    fallback: None,
                    model: Some("model".into()),
                    total: 2,
                    reused: 0,
                },
            );
            out
        };
        let out = search(2, "other topic");
        assert_eq!(out.ranked_work, BTreeSet::from([ReferenceId(9)]));
        assert_eq!(out.hits.len(), 2);
        assert_eq!(out.hits[0].page, 1);
        assert!(reason_text(&out.reasons[0]).contains("sleep"));
        assert_eq!(out.hits[1].page, 2);
        assert!(reason_text(&out.reasons[1]).contains("cos"));
        assert!(!reason_text(&out.reasons[1]).contains("sleep"));
        let separate = search(1, "other topic");
        assert_eq!(separate.ranked_work.len(), 1);
        assert_eq!(separate.hits.len(), 2);
        assert_eq!(separate.hits[1].quote, "other topic");
        assert!(reason_text(&separate.reasons[1]).contains("cos"));
        let same = search(1, "sleep");
        assert_eq!(same.hits.len(), 1);
        assert!(
            reason_text(&same.reasons[0]).contains("sleep")
                && reason_text(&same.reasons[0]).contains("cos")
        );
    }

    #[test]
    fn changed_primary_decision_invalidates_a_ranked_scope()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("papers");
        crate::ui::document_samples::seed(&path)?;
        let paper = crate::services::research::test_records(&path)?.remove(0);
        let report = data::candidates(&path, &[paper.id])?[0].0;
        let spec = ProjectSpec::new("Scope", "").ok_or("project")?;
        let book = execute(
            &path,
            None,
            Operation::Create(spec, STARTERS[0].definitions(), vec![report]),
        )?
        .book
        .ok_or("project")?;
        let stamp = ScopeStamp::capture(&book, false);
        stamp.verify(&path).map_err(data::explain)?;
        execute(
            &path,
            Some(book.project.id),
            Operation::Screen(
                book.rows[0].latest.clone(),
                Assessment::new(Decision::Exclude, "Other cohort").ok_or("decision")?,
            ),
        )?;
        assert_eq!(
            stamp.verify(&path),
            Err(crate::contracts::research::Failure::Stale)
        );
        Ok(())
    }

    #[test]
    fn no_model_hybrid_preserves_the_scoped_bm25_search_log()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("papers");
        crate::ui::document_samples::seed(&path)?;
        let query = Query {
            field: SearchField::Title,
            term: String::new(),
            scope: Scope::All,
            pdf: PdfFilter::All,
            sort: SearchSort::YearDescending,
            offset: 0,
            limit: 1,
            generation: 0,
        };
        let ids = resolve(&path, &query, None, false)?;
        let request = SearchInput {
            path: &path,
            area: Area::Checked,
            target: Target::Paper,
            query,
            checked: ids[..1].to_vec(),
            filtered: true,
            book: None,
            view: None,
            force: false,
            method: Some(Method::Hybrid),
            similar: None,
            suggest: false,
        }
        .request("sample".into(), "2026-01-01".into(), "Seed")?;
        let out = run(
            request,
            &AtomicBool::new(false),
            async_channel::bounded(1).0,
        )?;
        assert_eq!(out.records.len(), 1);
        assert_eq!(out.records[0].work, ids[0]);
        assert_eq!(out.log.method, "BM25 (hybrid fallback)");
        assert_eq!(out.log.model, "None");
        assert!(matches!(out.notice, Some(Notice::Fallback(_))));
        Ok(())
    }

    #[test]
    fn intersects_all_pages_with_the_selected_research_scope()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("papers");
        crate::ui::document_samples::seed(&db)?;
        let mut q = Query {
            field: SearchField::Title,
            term: "sample".into(),
            scope: Scope::All,
            pdf: PdfFilter::All,
            sort: SearchSort::YearDescending,
            offset: 100,
            limit: 1,
            generation: 0,
        };
        let ids = resolve(&db, &q, None, true)?;
        assert!(ids.len() > 1);
        assert!(resolve(&db, &q, Some(&[]), true)?.is_empty());
        assert_eq!(resolve(&db, &q, Some(&ids[..1]), true)?, &ids[..1]);
        q.term = "unmatched".into();
        assert!(resolve(&db, &q, None, true)?.is_empty());
        assert_eq!(resolve(&db, &q, None, false)?, ids);
        q.scope = Scope::Trash;
        assert!(resolve(&db, &q, None, true).is_err());
        Ok(())
    }

    #[test]
    fn the_source_picker_separates_metadata_and_research_notes()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("papers");
        crate::ui::document_samples::seed(&db)?;
        let paper = crate::services::research::test_records(&db)?.remove(0);
        assert!(paper_match(&paper, "sample journal", false).is_some());
        assert!(paper_match(&paper, "sample journal", true).is_none());
        assert!(paper_match(&paper, "sample", true).is_some());
        let report = data::candidates(&db, &[paper.id])?[0].0;
        let p = ProjectSpec::new("A", "").ok_or("project")?;
        let b = execute(
            &db,
            None,
            Operation::Create(p, STARTERS[0].definitions(), vec![report]),
        )?
        .book
        .ok_or("project")?;
        let project = Some(b.project.id);
        let edit = Edit::new(&b.rows[0], &b.fields[0], &b);
        let b = execute(
            &db,
            project,
            Operation::Cell(edit.request(), Cell::Value("A local question".into()), None),
        )?
        .book
        .ok_or("note")?;
        assert_eq!(notes(&b, "local", &[paper.id], 1000).len(), 1);
        assert!(notes(&b, "local", &[], 1000).is_empty());
        use reference_domain::review::{FullAssessment, FullDecision};
        let assessment = Assessment::new(Decision::Include, "").ok_or("primary")?;
        let b = execute(
            &db,
            project,
            Operation::Screen(b.rows[0].latest.clone(), assessment.clone()),
        )?
        .book
        .ok_or("screened")?;
        let full = FullAssessment {
            decision: FullDecision::Exclude,
            reason: "Dropout".into(),
            note: "Crossover".into(),
            study: String::new(),
        };
        let b = execute(
            &db,
            project,
            Operation::Full(b.rows[0].latest.clone(), None, full),
        )?
        .book
        .ok_or("full")?;
        assert_eq!(notes(&b, "dropout", &[paper.id], 1000).len(), 1);
        assert_eq!(notes(&b, "crossover", &[paper.id], 1000).len(), 1);
        assert!(notes(&b, "crossover", &[], 1000).is_empty());
        let b = execute(
            &db,
            project,
            Operation::Screen(b.rows[0].latest.clone(), assessment),
        )?
        .book
        .ok_or("rescreened")?;
        assert!(notes(&b, "dropout", &[paper.id], 1000).is_empty());
        Ok(())
    }
}

use gpui_kit::component::input::InputEvent;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

struct Warmup(Arc<AtomicBool>);
impl Drop for Warmup {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

#[derive(Default)]
pub(super) struct Search {
    warmup: Option<Warmup>,
    area: Area,
    method: Option<Method>,
    similar: Option<ReferenceId>,
    suggest: bool,
    filtered: bool,
    target: Target,
    _watch: Option<gpui::Subscription>,
    pub(super) stop: Option<Arc<AtomicBool>>,
    pub(super) progress: String,
    output: Option<Matches>,
    page: usize,
    files: bool,
}
const PAGE: usize = 35;

impl Search {
    pub(super) fn hit(&self, n: usize) -> Option<&PdfHit> {
        self.output.as_ref()?.hits.get(n)
    }
    pub(super) fn count(&self) -> usize {
        self.output.as_ref().map_or(0, |s| s.hits.len())
    }
    fn reset(&mut self) {
        self.output = None;
        self.page = 0;
        self.files = false;
    }
    pub(super) fn stop(&self) -> bool {
        if let Some(warmup) = &self.warmup {
            warmup.0.store(true, Ordering::Release);
        }
        if let Some(stop) = &self.stop {
            stop.store(true, Ordering::Release);
            return true;
        }
        false
    }
}

fn explain(error: SearchError) -> String {
    match error {
        SearchError::Project(e) => data::explain(e),
        SearchError::Search(e) => indexing::explain(e),
        SearchError::NoSeeds => t("need-included").into(),
        SearchError::LiteralOnly => t("literal-only").into(),
    }
}

fn run(
    job: Request,
    stop: &AtomicBool,
    tx: async_channel::Sender<String>,
) -> Result<Matches, String> {
    job.run(stop, crate::ui::decode_index, |event| {
        let text = match event {
            Progress::File(n, total, name) => return indexing::notify(&tx, n, total, name),
            Progress::Prepare(None) => t("prepare-pdf").into(),
            Progress::Prepare(Some(n)) => format!("{}  {n}", t("prepare-pdf")),
            Progress::Vectors(done, total) => indexing::progress(done, total),
        };
        // Never stall a search for an older frame still in the channel.
        let _ = tx.try_send(text);
    })
    .map_err(explain)
}

fn notice_text(notice: &Notice, model: &str) -> String {
    match notice {
        Notice::Prepared(total, reused) => format!(
            "{} {}   {} {}",
            t("pdf-fragments"),
            total,
            t("pdf-reused"),
            reused
        ),
        Notice::NoCache => t("pdf-no-cache").into(),
        Notice::Fallback(reason) => format!("{}  {}", t("fallback"), indexing::describe(reason)),
        Notice::Reused(reused, total) => format!(
            "{}  {} / {}   {}",
            t("reuse"),
            reused,
            total,
            model.split(" / ").next().unwrap_or_default()
        ),
    }
}

fn reason_text(reason: &Reason) -> String {
    let mut labels = Vec::new();
    if reason.direct {
        labels.push(t("exact-id").into());
    }
    if let Some((score, terms)) = &reason.terms {
        let terms = terms
            .iter()
            .take(6)
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(", ");
        labels.push(format!("BM25 {score:.2} ({terms})"));
    }
    if let Some(score) = reason.cosine {
        labels.push(format!("cos {score:.3}"));
    }
    labels.join("   ")
}

impl Desk {
    pub(super) fn lookup(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.form(Mode::Find, &[""], w, cx);
        let watch = cx.subscribe_in(&self.inputs[0], w, |d, input, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::PressEnter { .. })
                && !input.read(cx).is_composing()
                && matches!(d.mode, Mode::Find)
            {
                d.search_now(false, cx);
            }
        });
        self.search = Search {
            area: if self.project().is_some() {
                Area::Project
            } else {
                Area::Library
            },
            _watch: Some(watch),
            ..Default::default()
        };
    }

    pub(super) fn similar_search(
        &mut self,
        work: ReferenceId,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let area = self.search.area;
        let filtered = self.search.filtered;
        self.lookup(w, cx);
        self.search.target = Target::Abstract;
        self.search.area = area;
        self.search.filtered = filtered;
        self.search.method = Some(Method::Hybrid);
        self.search.similar = Some(work);
        self.search_now(false, cx);
    }

    fn search_now(&mut self, force: bool, cx: &mut Context<Self>) {
        self.submit_search(force, false, cx)
    }

    fn submit_search(&mut self, force: bool, prepare_only: bool, cx: &mut Context<Self>) {
        if self.search.stop.is_some() || self.busy {
            return;
        }
        let Some(ids) = self.chosen_ids(cx) else {
            return self.fail(t("library-changed"), cx);
        };
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let query = owner.read(cx).query.clone();
        let input = SearchInput {
            path: &self.path,
            area: self.search.area,
            target: self.search.target,
            checked: ids,
            query,
            filtered: self.search.filtered,
            book: self.data.book.as_deref(),
            view: self.active_view().map(|v| &v.spec),
            force,
            method: if prepare_only {
                None
            } else {
                self.search.method
            },
            similar: self.search.similar,
            suggest: self.search.suggest,
        };
        let term = if prepare_only {
            String::new()
        } else {
            self.value(0, cx)
        };
        let job = match input.request(
            term,
            time::OffsetDateTime::now_utc().date().to_string(),
            t("seed"),
        ) {
            Ok(request) => request,
            Err(error) => return self.fail(&explain(error), cx),
        };
        self.error.clear();
        self.search.reset();
        self.search.progress = t("busy").into();
        let stop = Arc::new(AtomicBool::new(false));
        self.search.stop = Some(stop.clone());
        let (tx, rx) = async_channel::bounded(1);
        let task = cx.background_spawn(async move { run(job, &stop, tx) });
        cx.spawn(async move |desk, cx| {
            while let Ok(progress) = rx.recv().await {
                if desk
                    .update(cx, |d, cx| {
                        d.search.progress = progress;
                        cx.notify();
                    })
                    .is_err()
                {
                    return;
                }
            }
            let result = task.await;
            // The project window may have closed before the final read.
            let _ = desk.update(cx, |d, cx| {
                let cancelled = d
                    .search
                    .stop
                    .take()
                    .is_some_and(|s| s.load(Ordering::Acquire));
                if cancelled {
                    d.error = t("stopped").into();
                } else if d.chosen_ids(cx).is_none() {
                    d.error = t("library-changed").into();
                } else {
                    match result {
                        Ok(out) => {
                            d.search.files = out.log.query.is_empty();
                            d.search.output = Some(out);
                        }
                        Err(e) => d.error = e,
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

fn state_name(state: PdfState) -> &'static str {
    t(match state {
        PdfState::Pending => "pending",
        PdfState::Processing => "processing",
        PdfState::Ready => "ready",
        PdfState::Protected => "protected",
        PdfState::NoText => "no-text",
        PdfState::Missing => "broken",
        PdfState::Failed => "failed",
    })
}

impl Desk {
    pub(super) fn finder(&self, cx: &Context<Self>) -> Div {
        let search = &self.search;
        let mut head = v_flex().gap_2().child(heading(t("find")));
        if search.stop.is_some() {
            return head
                .child(muted(search.progress.clone()))
                .child(h_flex().child(button("stop", t("stop"), cx, |d, _, _| {
                    d.search.stop();
                })));
        }
        let mut sources = h_flex().gap_1().flex_wrap();
        for (target, key) in [
            (Target::Pdf, "fulltext"),
            (Target::Paper, "bibliographic"),
            (Target::Abstract, "brief"),
            (Target::Notes, "notebook"),
        ] {
            if self.project().is_none() && target == Target::Notes {
                continue;
            }
            sources = sources.child(
                button(key, t(key), cx, move |d, _, cx| {
                    d.search.reset();
                    d.search.target = target;
                    d.search.similar = None;
                    d.search.suggest = false;
                    if target == Target::Notes {
                        d.search.area = Area::Project;
                        d.search.warmup = None;
                        d.search.method = None;
                    }
                    cx.notify();
                })
                .when(search.target == target, |b| b.primary()),
            );
        }
        sources = sources.child(
            button("similar", t("similar"), cx, |d, w, cx| {
                if let Some(ids) = d.chosen_ids(cx)
                    && ids.len() == 1
                {
                    d.similar_search(ids[0], w, cx);
                } else {
                    d.fail(t("need-one"), cx);
                }
            })
            .when(search.similar.is_some(), |b| b.primary()),
        );
        if self.project().is_some() {
            sources = sources.child(
                button("suggest", t("suggest"), cx, |d, _, cx| {
                    d.search.reset();
                    d.error.clear();
                    d.search.similar = None;
                    d.search.suggest = true;
                    d.search.target = Target::Abstract;
                    d.search.area = Area::Library;
                    d.search.method = Some(Method::Hybrid);
                    d.search_now(false, cx);
                })
                .when(search.suggest, |b| b.primary()),
            );
        }
        let mut scopes = h_flex().gap_1().flex_wrap();
        for (area, key) in [
            (Area::Library, "scope-all"),
            (Area::Checked, "scope-chosen"),
            (Area::Project, "scope-project"),
            (Area::Visible, "scope-view"),
            (Area::Included, "scope-included"),
            (Area::Final, "scope-final"),
        ] {
            if matches!(area, Area::Library | Area::Checked) {
                if search.target == Target::Notes {
                    continue;
                }
            } else if self.project().is_none() {
                continue;
            }
            scopes = scopes.child(
                button(key, t(key), cx, move |d, _, cx| {
                    d.search.reset();
                    d.search.area = area;
                    d.search.suggest = false;
                    cx.notify();
                })
                .when(search.area == area, |b| b.primary()),
            );
        }
        scopes = scopes.child(
            button("combine", t("scope-filter"), cx, |d, _, cx| {
                d.search.reset();
                d.search.filtered = !d.search.filtered;
                cx.notify();
            })
            .when(search.filtered, |b| b.primary()),
        );
        head = head
            .child(sources)
            .child(scopes)
            .when(search.filtered, |d| d.child(muted(t("scope-help"))))
            .when(search.similar.is_none() && !search.suggest, |d| {
                d.child(self.input(
                    0,
                    if search.target == Target::Pdf && search.method.is_none() {
                        "find-term"
                    } else {
                        "find-text"
                    },
                ))
            })
            .when(search.similar.is_some() || search.suggest, |d| {
                d.child(muted(t(if search.suggest {
                    "suggest-info"
                } else {
                    "similar-info"
                })))
            })
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        button("run", t("find-now"), cx, |d, _, cx| d.search_now(false, cx))
                            .primary(),
                    )
                    .when(search.target == Target::Pdf, |v| {
                        v.when(search.similar.is_none() && !search.suggest, |row| {
                            row.child(button("prepare-pdf", t("prepare-pdf"), cx, |d, _, cx| {
                                d.submit_search(false, true, cx)
                            }))
                        })
                        .child(button(
                            "force",
                            t("force"),
                            cx,
                            |d, _, cx| d.search_now(true, cx),
                        ))
                    })
                    .child(back(cx))
                    .flex_wrap()
                    .when(search.target != Target::Notes, |row| {
                        let mut row = row;
                        for (method, key) in [
                            (None, "literal"),
                            (Some(Method::Keywords), "bm25"),
                            (Some(Method::Semantic), "meaning"),
                            (Some(Method::Hybrid), "hybrid"),
                        ] {
                            row = row.child(
                                button(key, t(key), cx, move |d, _, cx| {
                                    d.search.reset();
                                    d.error.clear();
                                    d.search.method = method;
                                    if matches!(method, Some(Method::Semantic | Method::Hybrid)) {
                                        let path = d.path.clone();
                                        let stop = Arc::new(AtomicBool::new(false));
                                        let seeded = d.search.similar.is_some() || d.search.suggest;
                                        d.search.warmup = Some(Warmup(stop.clone()));
                                        cx.background_spawn(async move {
                                            // The requested search reports any persistent model error.
                                            let _ = semantic::prewarm(&path, method, seeded, &stop);
                                        })
                                        .detach();
                                    } else {
                                        d.search.warmup = None;
                                    }
                                    if method.is_none() {
                                        d.search.similar = None;
                                        d.search.suggest = false;
                                    }
                                    cx.notify();
                                })
                                .when(search.method == method, |b| b.primary()),
                            );
                        }
                        row
                    })
                    .child(button("models", t("models"), cx, |d, w, cx| {
                        d.model_settings(w, cx)
                    })),
            );
        if search.target == Target::Pdf {
            head = head.child(muted(t("find-hint")));
        }
        let Some(out) = &search.output else {
            return head;
        };
        let destinations = out.hits.len() + out.records.len();
        let count = if search.method.is_some() {
            out.ranked_work.len()
        } else {
            destinations
        };
        let mut summary = h_flex().gap_2().flex_wrap().child(
            button(
                "matches",
                format!(
                    "{}  {count}   {}",
                    t(if search.method.is_some() {
                        "ranked"
                    } else {
                        "hits"
                    }),
                    out.log.query
                ),
                cx,
                |d, _, cx| {
                    d.search.page = 0;
                    d.search.files = false;
                    cx.notify();
                },
            )
            .when(!search.files, |b| b.primary())
            .disabled(out.log.query.is_empty()),
        );
        if search.target == Target::Pdf {
            let (ready, n) = out.coverage();
            let blanks: usize = out.files.iter().map(|f| f.blank_pages).sum();
            summary = summary
                .child(
                    button(
                        "coverage",
                        format!("{}   {ready}/{n}", t("files")),
                        cx,
                        |d, _, cx| {
                            d.search.files = true;
                            d.search.page = 0;
                            cx.notify();
                        },
                    )
                    .when(search.files, |b| b.primary()),
                )
                .child(muted(format!(
                    "{} {}    {} {blanks}",
                    t("incomplete"),
                    n - ready,
                    t("blanks")
                )));
        }
        let total = if search.files {
            out.files.len()
        } else {
            destinations
        };
        let page = search.page;
        if total > PAGE {
            summary = summary
                .child(
                    button("earlier", "<", cx, move |d, _, cx| {
                        d.search.page = page.saturating_sub(1);
                        cx.notify();
                    })
                    .disabled(page == 0),
                )
                .child(format!("{} / {}", page + 1, total.div_ceil(PAGE)))
                .child(
                    button("later", ">", cx, move |d, _, cx| {
                        d.search.page = page + 1;
                        cx.notify();
                    })
                    .disabled((page + 1) * PAGE >= total),
                );
        }
        if self.project().is_some() && !out.log.query.is_empty() && !out.truncated {
            summary = summary.child(button("log-result", t("log-result"), cx, |d, w, cx| {
                if let Some(out) = &d.search.output {
                    let works = out.works();
                    d.start_log(Some((out.log.clone(), works)), w, cx);
                }
            }));
        }
        head = head
            .child(summary)
            .when_some(out.notice.as_ref(), |d, notice| {
                d.child(muted(notice_text(notice, &out.log.model)))
            })
            .when(!search.files && out.truncated, |d| {
                d.child(muted(t("limited")))
            })
            .when(total == 0, |d| {
                d.child(muted(t(if search.files { "none" } else { "not-found" })))
            });
        let mut prior = None;
        for i in page * PAGE..total.min((page + 1) * PAGE) {
            let (id, title, detail, where_to) = if search.files {
                let src = &out.files[i];
                let a = &src.attachment;
                (
                    a.work_id,
                    &src.title,
                    format!(
                        "{}   {}    {} pp.  {} {}",
                        a.name,
                        state_name(src.state),
                        src.pages,
                        t("blanks"),
                        src.blank_pages
                    ),
                    Place::file(a.work_id, a.id),
                )
            } else if let Some(hit) = out.hits.get(i) {
                let snippet = hit
                    .excerpt
                    .replacen(&hit.quote, &format!("[{}]", hit.quote), 1);
                (
                    hit.work_id,
                    &hit.title,
                    format!("{}   p.{}    {snippet}", hit.name, hit.page),
                    Place::hit(i, hit),
                )
            } else {
                let row = &out.records[i];
                let (detail, field) = match &row.note {
                    Some(NoteSource::Full) => (format!("{}    {}", t("s-full"), row.detail), None),
                    Some(NoteSource::Field(id, name)) => {
                        (format!("{name}   {}", row.detail), Some(*id))
                    }
                    _ => (row.detail.clone(), None),
                };
                (row.work, &row.title, detail, Place::paper(row.work, field))
            };
            let detail = if !search.files
                && let Some(reason) = out.reasons.get(i)
            {
                format!("{}    {detail}", reason_text(reason))
            } else {
                detail
            };
            if prior != Some(id) {
                head = head.child(
                    div()
                        .pt_2()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title.clone()),
                );
            }
            prior = Some(id);
            head = head.child(
                div()
                    .id(("result", i))
                    .p_2()
                    .cursor_pointer()
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .hover(|s| s.bg(rgb(TINT)))
                    .text_color(rgb(ACCENT))
                    .child(detail.replace(['\n', '\r', '\u{c}'], " "))
                    .on_click(cx.listener(move |d, _, w, cx| d.open_page(where_to.clone(), w, cx))),
            );
        }
        head
    }
}
