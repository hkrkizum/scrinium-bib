//! Resolve the complete library query before indexing. An empty filter must
//! never widen the selected scope to the whole database.
use super::*;
use crate::contracts::Query;
use crate::services::semantic::{self, Corpus};
use reference_domain::discovery::Method;
use reference_domain::project::ProjectScope;
use reference_domain::review::SearchSpec;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::{Scope, SearchField};
    use crate::services::semantic::literal::paper_match;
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
        assert!(out.reasons[0].contains("sleep"));
        assert_eq!(out.hits[1].page, 2);
        assert!(out.reasons[1].contains("cos"));
        assert!(!out.reasons[1].contains("sleep"));
        let separate = search(1, "other topic");
        assert_eq!(separate.ranked_work.len(), 1);
        assert_eq!(separate.hits.len(), 2);
        assert_eq!(separate.hits[1].quote, "other topic");
        assert!(separate.reasons[1].contains("cos"));
        let same = search(1, "sleep");
        assert_eq!(same.hits.len(), 1);
        assert!(same.reasons[0].contains("sleep") && same.reasons[0].contains("cos"));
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
        let request = Request {
            snapshot: None,
            path,
            term: "sample".to_owned(),
            target: Target::Paper,
            query,
            selection: Some(ids[..1].to_vec()),
            filtered: true,
            project: None,
            force: false,
            method: Some(Method::Hybrid),
            seeds: vec![],
            outside: vec![],
        };
        let out = request.run(&AtomicBool::new(false), async_channel::bounded(1).0)?;
        assert_eq!(out.records.len(), 1);
        assert_eq!(out.records[0].work, ids[0]);
        assert_eq!(out.log.method, "BM25 (hybrid fallback)");
        assert_eq!(out.log.model, "None");
        assert!(!out.notice.is_empty());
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
        assert_eq!(notes(&b, "local", &[paper.id]).len(), 1);
        assert!(notes(&b, "local", &[]).is_empty());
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
        assert_eq!(notes(&b, "dropout", &[paper.id]).len(), 1);
        assert_eq!(notes(&b, "crossover", &[paper.id]).len(), 1);
        assert!(notes(&b, "crossover", &[]).is_empty());
        let b = execute(
            &db,
            project,
            Operation::Screen(b.rows[0].latest.clone(), assessment),
        )?
        .book
        .ok_or("rescreened")?;
        assert!(notes(&b, "dropout", &[paper.id]).is_empty());
        Ok(())
    }
}

use crate::services::semantic::literal::resolve;
use std::collections::HashSet;

struct Record {
    work: ReferenceId,
    title: String,
    detail: String,
    field: Option<FieldId>,
}

fn notes(
    book: &reference_domain::project::ResearchSnapshot,
    needle: &str,
    ids: &[ReferenceId],
) -> Vec<Record> {
    use crate::services::research::notes::{self, NoteSource};
    notes::find(book, needle, ids, MAX + 1)
        .into_iter()
        .map(|row| {
            let text = row.text;
            let (detail, field) = match row.source {
                NoteSource::Screening => (text, None),
                NoteSource::Full => (format!("{}    {text}", t("s-full")), None),
                NoteSource::Field(id, name) => (format!("{name}   {text}"), Some(id)),
            };
            Record {
                work: row.work,
                title: row.title,
                detail,
                field,
            }
        })
        .collect()
}

use crate::services::semantic::{PdfHit, PdfSource, PdfState};
use gpui_kit::component::input::InputEvent;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Area {
    #[default]
    Library,
    Checked,
    Project,
    Visible,
    Included,
    Final,
}
#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Target {
    #[default]
    Pdf,
    Paper,
    Abstract,
    Notes,
}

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
#[derive(Default)]
struct Matches {
    log: SearchSpec,
    notice: String,
    reasons: Vec<String>,
    ranked_work: BTreeSet<ReferenceId>,
    records: Vec<Record>,
    hits: Vec<PdfHit>,
    files: Vec<PdfSource>,
    truncated: bool,
    term: String,
}
const MAX: usize = 1000;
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

use crate::services::research::ScopeStamp;

struct Request {
    snapshot: Option<ScopeStamp>,
    path: PathBuf,
    term: String,
    target: Target,
    query: Query,
    filtered: bool,
    selection: Option<Vec<ReferenceId>>,
    project: Option<ProjectId>,
    force: bool,
    method: Option<Method>,
    seeds: Vec<ReferenceId>,
    outside: Vec<ReferenceId>,
}

impl Request {
    fn run(
        mut self,
        stop: &AtomicBool,
        tx: async_channel::Sender<String>,
    ) -> Result<Matches, String> {
        let stamp = self.snapshot.take();
        let path = self.path.clone();
        crate::services::research::scoped(&path, stamp.as_ref(), data::explain, || {
            self.search(stop, tx)
        })
    }

    fn search(
        self,
        stop: &AtomicBool,
        tx: async_channel::Sender<String>,
    ) -> Result<Matches, String> {
        let mut out = Matches {
            term: self.term,
            ..Default::default()
        };
        let mut ids = resolve(
            &self.path,
            &self.query,
            self.selection.as_deref(),
            self.filtered,
        )
        .map_err(indexing::explain)?;
        if !self.outside.is_empty() {
            let enrolled: HashSet<_> = self.outside.into_iter().collect();
            ids.retain(|id| !enrolled.contains(id));
        }
        if self.target == Target::Pdf
            && (self.force || self.method.is_some() || out.term.is_empty())
        {
            indexing::refresh(&self.path, &ids, self.force, stop, &tx)?;
            if self.method.is_none() && out.term.is_empty() {
                let _ = tx.try_send(t("prepare-pdf").into());
                match semantic::precompute_pages(&self.path, &ids, stop, |n| {
                    let _ = tx.try_send(format!("{}  {n}", t("prepare-pdf")));
                }) {
                    Ok(prepared) => {
                        out.files = prepared.files;
                        out.notice = format!(
                            "{} {}   {} {}",
                            t("pdf-fragments"),
                            prepared.total,
                            t("pdf-reused"),
                            prepared.reused
                        );
                        return Ok(out);
                    }
                    Err(semantic::Failure::Database) => out.notice = t("pdf-no-cache").into(),
                    Err(error) => return Err(indexing::explain(error)),
                }
            }
        }
        if let Some(method) = self.method {
            let source = match self.target {
                Target::Pdf => Corpus::Pages,
                Target::Abstract => Corpus::Brief,
                Target::Paper => Corpus::Metadata,
                Target::Notes => return Err(t("literal-only").into()),
            };
            let plan = semantic::Plan {
                method,
                term: out.term.clone(),
                source,
                seeds: self.seeds,
            };
            let data = semantic::run(&self.path, &plan, &ids, stop, |done, total| {
                // Skip obsolete progress when the previous frame is still queued.
                let _ = tx.try_send(indexing::progress(done, total));
            })
            .map_err(indexing::explain)?;
            out.ranked(method, data);
            return Ok(out);
        }
        let needle = out.term.to_lowercase();
        match self.target {
            Target::Pdf => {
                let result = if self.force || out.term.is_empty() {
                    semantic::pdf::literal(&self.path, &ids, &out.term, MAX + 1, stop)
                } else {
                    semantic::pdf::literal_with_refresh(
                        &self.path,
                        &ids,
                        &out.term,
                        MAX + 1,
                        stop,
                        |done, total, name| indexing::notify(&tx, done, total, name),
                        crate::ui::decode_index,
                    )
                }
                .map_err(indexing::explain)?;
                out.files = result.files;
                out.hits = result.hits;
            }
            Target::Notes => {
                let book = crate::services::research::snapshot(
                    &self.path,
                    self.project.ok_or(t("stale"))?,
                )
                .map_err(data::explain)?;
                out.records = notes(&book, &needle, &ids);
            }
            Target::Paper | Target::Abstract => {
                let rows = semantic::literal::papers(
                    &self.path,
                    &ids,
                    &needle,
                    self.target == Target::Abstract,
                    MAX + 1,
                    stop,
                )
                .map_err(indexing::explain)?;
                out.records.extend(rows.into_iter().map(|row| Record {
                    work: row.work,
                    title: row.title,
                    detail: row.detail,
                    field: None,
                }));
            }
        }
        out.truncated = out.hits.len() > MAX || out.records.len() > MAX;
        out.hits.truncate(MAX);
        out.records.truncate(MAX);
        Ok(out)
    }
}

impl Matches {
    fn ranked(&mut self, method: Method, data: semantic::Output) {
        self.log.method = match method {
            Method::Keywords => "BM25",
            Method::Semantic => "Cosine",
            Method::Hybrid if data.fallback.is_some() => "BM25 (hybrid fallback)",
            Method::Hybrid => "BM25 + cosine (RRF k=60)",
        }
        .into();
        self.log.model = data.model.unwrap_or_else(|| "None".into());
        self.notice = if let Some(reason) = data.fallback {
            let why = indexing::explain(reason);
            format!("{}  {why}", t("fallback"))
        } else if method == Method::Keywords {
            String::new()
        } else {
            format!(
                "{}  {} / {}   {}",
                t("reuse"),
                data.reused,
                data.total,
                self.log.model.split(" / ").next().unwrap_or_default()
            )
        };
        self.files = data.files;
        self.truncated = data.rows.len() > MAX;
        for result in data.rows.into_iter().take(MAX) {
            self.ranked_work.insert(result.work);
            let mut labels = Vec::new();
            if result.direct {
                labels.push(t("exact-id").into());
            }
            let mut page = None;
            if let Some(evidence) = result.lexical {
                let terms = evidence
                    .terms
                    .into_iter()
                    .take(6)
                    .collect::<Vec<_>>()
                    .join(", ");
                labels.push(format!("BM25 {:.2} ({terms})", evidence.score));
                page = evidence.page;
            }
            if let Some(evidence) = result.semantic {
                if let Some(hit) = evidence.page {
                    if let Some(previous) = page.take() {
                        if previous.same_passage(&hit) {
                            page = Some(previous);
                        } else {
                            self.hits.push(previous);
                            self.reasons.push(labels.join("   "));
                            labels.clear();
                            page = Some(hit);
                        }
                    } else {
                        page = Some(hit);
                    }
                }
                labels.push(format!("cos {:.3}", evidence.score));
            }
            self.reasons.push(labels.join("   "));
            if let Some(hit) = page {
                self.hits.push(hit);
            } else {
                self.records.push(Record {
                    work: result.work,
                    title: result.title,
                    detail: result.text,
                    field: None,
                });
            }
        }
    }

    fn coverage(&self) -> (usize, usize) {
        (
            self.files
                .iter()
                .filter(|f| f.state == PdfState::Ready)
                .count(),
            self.files.len(),
        )
    }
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

    // Snapshot filters at execution, never when a user later opens the log.
    fn search_spec(&self, query: &Query, cx: &App) -> SearchSpec {
        let target = match self.search.target {
            Target::Pdf => "PDF",
            Target::Abstract => "Title + Abstract",
            Target::Paper => "Bibliography",
            Target::Notes => "Research notes + fields",
        };
        let area = match self.search.area {
            Area::Library => "Library",
            Area::Project => "Project",
            Area::Visible => "View",
            Area::Checked => "Selection",
            Area::Included => "Title/abstract included",
            Area::Final => "Full-text included",
        };
        let mut scope = format!("{target} / {area}");
        if self.search.area == Area::Visible
            && let Some(view) = self.active_view()
        {
            scope.push_str(&format!(" ({}, {})", view.spec.name, view.spec.filter));
            if let Some(condition) = view.spec.condition {
                scope.push_str(&format!(" / {condition:?}"));
            }
        }
        if self.search.filtered {
            scope.push_str(&format!(
                " / {:?} / PDF {:?} / {:?} = {}",
                query.scope, query.pdf, query.field, query.term
            ));
        }
        let pdf = self.search.target == Target::Pdf;
        SearchSpec {
            source: "Scrinium Bib".into(),
            query: self.value(0, cx),
            date: time::OffsetDateTime::now_utc().date().to_string(),
            target: scope,
            method: if pdf { "Normalized literal" } else { "Literal" }.into(),
            model: "None".into(),
            index_version: if pdf {
                format!("PDF v{}", semantic::PDF_INDEX_REVISION)
            } else {
                String::from("Live")
            },
            ..Default::default()
        }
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
        let select = |scope: ProjectScope| {
            self.data.book.as_ref().map(|book| {
                book.select(scope, None)
                    .into_iter()
                    .map(|r| r.work)
                    .collect()
            })
        };
        let selection = match self.search.area {
            Area::Library => None,
            Area::Checked => Some(ids),
            Area::Visible => select(
                self.active_view()
                    .map_or(ProjectScope::All, |v| ProjectScope::Visible(&v.spec)),
            ),
            Area::Included => select(ProjectScope::Included),
            Area::Final => select(ProjectScope::Final),
            Area::Project => select(ProjectScope::All),
        };
        if self.search.area != Area::Library && selection.is_none() {
            return self.fail(t("stale"), cx);
        }
        let mut log = self.search_spec(&query, cx);
        let mut seeds = Vec::new();
        let mut outside = Vec::new();
        if let Some(work) = self.search.similar {
            seeds.push(work);
            log.target.push_str(" / similar papers");
        } else if self.search.suggest {
            let Some(book) = &self.data.book else {
                return;
            };
            outside.extend(book.rows.iter().map(|r| r.work));
            seeds.extend(
                book.select(ProjectScope::Final, None)
                    .into_iter()
                    .map(|r| r.work),
            );
            if seeds.is_empty() {
                return self.fail(t("need-included"), cx);
            }
            log.target.push_str(" / outside project");
        }
        if !seeds.is_empty() {
            log.query = format!(
                "{}: {}",
                t("seed"),
                seeds
                    .iter()
                    .map(|id| id.0.to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
        let scoped =
            self.search.suggest || !matches!(self.search.area, Area::Library | Area::Checked);
        if prepare_only {
            log.query.clear();
        }
        let job = Request {
            snapshot: self.data.book.as_ref().filter(|_| scoped).map(|book| {
                ScopeStamp::capture(
                    book,
                    self.search.area == Area::Visible || self.search.target == Target::Notes,
                )
            }),
            path: self.path.clone(),
            term: log.query.clone(),
            method: if prepare_only {
                None
            } else {
                self.search.method
            },
            seeds,
            outside,
            target: self.search.target,
            query,
            selection,
            filtered: self.search.filtered,
            project: self.project(),
            force,
        };
        if job.term.is_empty() && (job.target != Target::Pdf || job.method.is_some()) {
            return self.fail(t("enter-text"), cx);
        }
        self.error.clear();
        self.search.reset();
        self.search.progress = t("busy").into();
        let stop = Arc::new(AtomicBool::new(false));
        self.search.stop = Some(stop.clone());
        let (tx, rx) = async_channel::bounded(1);
        let task = cx.background_spawn(async move { job.run(&stop, tx) });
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
                        Ok(mut out) => {
                            if !out.log.method.is_empty() {
                                log.method = out.log.method;
                                log.model = out.log.model;
                                log.index_version.push_str(" / search v1");
                            }
                            out.log = log;
                            if !out.files.is_empty() {
                                let (ready, n) = out.coverage();
                                out.log.target.push_str(&format!("   PDF {ready}/{n}"));
                            }
                            d.search.files = out.term.is_empty();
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
                                        d.search.warmup = Some(Warmup(stop.clone()));
                                        cx.background_spawn(async move {
                                            // The requested search reports any persistent model error.
                                            let _ = semantic::prewarm(&path, method, &stop);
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
                    out.term
                ),
                cx,
                |d, _, cx| {
                    d.search.page = 0;
                    d.search.files = false;
                    cx.notify();
                },
            )
            .when(!search.files, |b| b.primary())
            .disabled(out.term.is_empty()),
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
        if self.project().is_some() && !out.term.is_empty() && !out.truncated {
            summary = summary.child(button("log-result", t("log-result"), cx, |d, w, cx| {
                if let Some(out) = &d.search.output {
                    let works = if d.search.method.is_some() {
                        out.ranked_work.clone()
                    } else {
                        out.hits
                            .iter()
                            .map(|h| h.work_id)
                            .chain(out.records.iter().map(|r| r.work))
                            .collect()
                    };
                    d.start_log(Some((out.log.clone(), works)), w, cx);
                }
            }));
        }
        head = head
            .child(summary)
            .when(!out.notice.is_empty(), |d| {
                d.child(muted(out.notice.clone()))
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
                (
                    row.work,
                    &row.title,
                    row.detail.clone(),
                    Place::paper(row.work, row.field),
                )
            };
            let detail = if !search.files
                && let Some(reason) = out.reasons.get(i)
            {
                format!("{reason}    {detail}")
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
