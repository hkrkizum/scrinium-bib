//! Resolve one immutable scope and produce both the displayed matches and
//! their search history. The caller owns rendering, progress text and decoding.
use super::{ScopeStamp, notes};
use crate::{
    contracts::{Query, research::Failure as ProjectError},
    services::{
        renderer::Indexing,
        semantic::{self, Corpus, PdfHit, PdfSource, PdfState},
    },
};
use reference_domain::{
    ReferenceId,
    discovery::Method,
    project::{ProjectScope, ResearchSnapshot},
    research::ProjectId,
    review::SearchSpec,
    worksheet::ViewSpec,
};
use std::{
    collections::{BTreeSet, HashSet},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

const MAX: usize = 1000;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum Area {
    #[default]
    Library,
    Checked,
    Project,
    Visible,
    Included,
    Final,
}
#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    #[default]
    Pdf,
    Paper,
    Abstract,
    Notes,
}

#[derive(Debug)]
pub enum Error {
    Project(ProjectError),
    Search(semantic::Failure),
    NoSeeds,
    LiteralOnly,
}
impl From<semantic::Failure> for Error {
    fn from(error: semantic::Failure) -> Self {
        Self::Search(error)
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for Error {}

pub enum Progress<'a> {
    File(usize, usize, &'a str),
    Prepare(Option<usize>),
    Vectors(usize, Option<usize>),
}
pub enum Notice {
    Prepared(usize, usize),
    NoCache,
    Fallback(semantic::Failure),
    Reused(usize, usize),
}

/// Borrow the current project only long enough to capture the request.
pub struct Input<'a> {
    pub path: &'a Path,
    pub area: Area,
    pub target: Target,
    pub query: Query,
    pub checked: Vec<ReferenceId>,
    pub book: Option<&'a ResearchSnapshot>,
    pub view: Option<&'a ViewSpec>,
    pub filtered: bool,
    pub similar: Option<ReferenceId>,
    pub suggest: bool,
    pub force: bool,
    pub method: Option<Method>,
}

/// One search bound to the library and project revision shown by the caller.
pub struct Request {
    snapshot: Option<ScopeStamp>,
    path: PathBuf,
    log: SearchSpec,
    target: Target,
    query: Query,
    filtered: bool,
    selection: Option<Vec<ReferenceId>>,
    project: Option<ProjectId>,
    force: bool,
    method: Option<Method>,
    seeds: Vec<ReferenceId>,
    outside: HashSet<ReferenceId>,
}

impl Input<'_> {
    // Capture the current view and filters now, not when a user saves the log.
    fn provenance(&self, term: String, date: String) -> SearchSpec {
        let target = match self.target {
            Target::Pdf => "PDF",
            Target::Abstract => "Title + Abstract",
            Target::Paper => "Bibliography",
            Target::Notes => "Research notes + fields",
        };
        let area = match self.area {
            Area::Library => "Library",
            Area::Project => "Project",
            Area::Visible => "View",
            Area::Checked => "Selection",
            Area::Included => "Title/abstract included",
            Area::Final => "Full-text included",
        };
        let mut scope = format!("{target} / {area}");
        if self.area == Area::Visible
            && let Some(view) = self.view
        {
            scope.push_str(&format!(" ({}, {})", view.name, view.filter));
            if let Some(condition) = view.condition {
                scope.push_str(&format!(" / {condition:?}"));
            }
        }
        if self.filtered {
            let q = &self.query;
            scope.push_str(&format!(
                " / {:?} / PDF {:?} / {:?} = {}",
                q.scope, q.pdf, q.field, q.term
            ));
        }
        let pdf = self.target == Target::Pdf;
        SearchSpec {
            source: "Scrinium Bib".into(),
            query: term,
            date,
            target: scope,
            method: if pdf { "Normalized literal" } else { "Literal" }.into(),
            model: "None".into(),
            index_version: if pdf {
                format!("PDF v{}", semantic::PDF_INDEX_REVISION)
            } else {
                "Live".into()
            },
            ..Default::default()
        }
    }

    /// Freeze the report scope and provenance before moving work off the UI thread.
    pub fn request(self, term: String, date: String, seed_label: &str) -> Result<Request, Error> {
        if self.target == Target::Notes && self.method.is_some() {
            return Err(Error::LiteralOnly);
        }
        let mut log = self.provenance(term, date);
        let select = |scope: ProjectScope| {
            self.book.map(|book| {
                book.select(scope, None)
                    .into_iter()
                    .map(|row| row.work)
                    .collect::<Vec<_>>()
            })
        };
        let selection = match self.area {
            Area::Library => None,
            Area::Checked => Some(self.checked),
            Area::Visible => select(self.view.map_or(ProjectScope::All, ProjectScope::Visible)),
            Area::Included => select(ProjectScope::Included),
            Area::Final => select(ProjectScope::Final),
            Area::Project => select(ProjectScope::All),
        };
        let stale = || Error::Project(ProjectError::Stale);
        let scoped = self.suggest
            || self.target == Target::Notes
            || !matches!(self.area, Area::Library | Area::Checked);
        let snapshot = if scoped {
            Some(ScopeStamp::capture(
                self.book.ok_or_else(stale)?,
                self.area == Area::Visible || self.target == Target::Notes,
            ))
        } else {
            None
        };
        let mut seeds = Vec::new();
        let mut outside = HashSet::new();
        if let Some(work) = self.similar {
            seeds.push(work);
            log.target.push_str(" / similar papers");
        } else if self.suggest {
            let book = self.book.ok_or_else(stale)?;
            outside.extend(book.rows.iter().map(|r| r.work));
            seeds = select(ProjectScope::Final).ok_or_else(stale)?;
            if seeds.is_empty() {
                return Err(Error::NoSeeds);
            }
            log.target.push_str(" / outside project");
        }
        if !seeds.is_empty() {
            log.query = format!(
                "{}: {}",
                seed_label,
                seeds
                    .iter()
                    .map(|id| id.0.to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
        if log.query.is_empty() && (self.target != Target::Pdf || self.method.is_some()) {
            return Err(semantic::Failure::Empty.into());
        }
        Ok(Request {
            snapshot,
            path: self.path.to_owned(),
            log,
            target: self.target,
            query: self.query,
            filtered: self.filtered,
            selection,
            project: self.book.map(|b| b.project.id),
            force: self.force,
            method: self.method,
            seeds,
            outside,
        })
    }
}

pub struct Record {
    pub work: ReferenceId,
    pub title: String,
    pub detail: String,
    pub note: Option<notes::NoteSource>,
}
#[derive(Default)]
pub struct Reason {
    pub direct: bool,
    pub terms: Option<(f64, Vec<String>)>,
    pub cosine: Option<f64>,
}
#[derive(Default)]
pub struct Matches {
    pub log: SearchSpec,
    pub notice: Option<Notice>,
    pub reasons: Vec<Reason>,
    pub ranked_work: BTreeSet<ReferenceId>,
    pub records: Vec<Record>,
    pub hits: Vec<PdfHit>,
    pub files: Vec<PdfSource>,
    pub truncated: bool,
}

fn running(stop: &AtomicBool) -> Result<(), Error> {
    if stop.load(Ordering::Acquire) {
        return Err(semantic::Failure::Stopped.into());
    }
    Ok(())
}
impl Request {
    /// Resolve the complete query, execute it and recheck the project before returning.
    pub fn run(
        self,
        stop: &AtomicBool,
        decode: semantic::pdf::Decoder,
        progress: impl FnMut(Progress<'_>),
    ) -> Result<Matches, Error> {
        let indexing = Indexing::with_decoder(Default::default(), decode);
        self.run_with_indexing(stop, &indexing, progress)
    }

    /// Use a single host context for document extraction and semantic search.
    pub fn run_with_indexing(
        self,
        stop: &AtomicBool,
        indexing: &Indexing,
        mut progress: impl FnMut(Progress<'_>),
    ) -> Result<Matches, Error> {
        running(stop)?;
        super::scoped(&self.path, self.snapshot.as_ref(), Error::Project, || {
            let mut ids = semantic::literal::resolve(
                &self.path,
                &self.query,
                self.selection.as_deref(),
                self.filtered,
            )?;
            ids.retain(|id| !self.outside.contains(id));
            running(stop)?;
            let mut out = self.search(&ids, stop, indexing, &mut progress)?;
            running(stop)?;
            if !out.files.is_empty() {
                let (ready, n) = out.coverage();
                out.log.target.push_str(&format!("   PDF {ready}/{n}"));
            }
            Ok(out)
        })
    }

    fn search(
        &self,
        ids: &[ReferenceId],
        stop: &AtomicBool,
        indexing: &Indexing,
        progress: &mut impl FnMut(Progress<'_>),
    ) -> Result<Matches, Error> {
        let decode = |bytes: &[u8], stop: &AtomicBool| indexing.decode(bytes, stop);
        let mut out = Matches {
            log: self.log.clone(),
            ..Default::default()
        };
        let term = &self.log.query;
        if self.target == Target::Pdf && self.method.is_none() && (self.force || term.is_empty()) {
            semantic::pdf::refresh(
                &self.path,
                ids,
                self.force,
                stop,
                |done, total, name| progress(Progress::File(done, total, name)),
                decode,
            )?;
            if term.is_empty() {
                progress(Progress::Prepare(None));
                match semantic::precompute_pages(&self.path, ids, stop, |n| {
                    progress(Progress::Prepare(Some(n)))
                }) {
                    Ok(prepared) => {
                        out.files = prepared.files;
                        out.notice = Some(Notice::Prepared(prepared.total, prepared.reused));
                        return Ok(out);
                    }
                    Err(semantic::Failure::Database) => out.notice = Some(Notice::NoCache),
                    Err(e) => return Err(e.into()),
                }
            }
        }
        if let Some(method) = self.method {
            let source = match self.target {
                Target::Pdf => Corpus::Pages,
                Target::Abstract => Corpus::Brief,
                Target::Paper => Corpus::Metadata,
                Target::Notes => return Err(Error::LiteralOnly),
            };
            let plan = semantic::Plan {
                method,
                term: term.clone(),
                source,
                seeds: self.seeds.clone(),
            };
            // File preparation and ranking share a synchronous progress sink.
            let sink = std::cell::RefCell::new(progress);
            let mut prepare = semantic::pdf::refresher(
                &self.path,
                self.force,
                stop,
                |i, n, name| sink.borrow_mut()(Progress::File(i, n, name)),
                decode,
            );
            let data = indexing.inference(&self.path).run(
                &plan,
                ids,
                stop,
                |done, total| sink.borrow_mut()(Progress::Vectors(done, total)),
                Some(&mut prepare),
            )?;
            out.ranked(method, data);
            return Ok(out);
        }
        let needle = term.to_lowercase();
        match self.target {
            Target::Pdf => {
                let result = if self.force || term.is_empty() {
                    semantic::pdf::literal(&self.path, ids, term, MAX + 1, stop)
                } else {
                    semantic::pdf::literal_with_refresh(
                        &self.path,
                        ids,
                        term,
                        MAX + 1,
                        stop,
                        |done, total, name| progress(Progress::File(done, total, name)),
                        decode,
                    )
                }?;
                out.files = result.files;
                out.hits = result.hits;
            }
            Target::Notes => {
                let project = self.project.ok_or(Error::Project(ProjectError::Stale))?;
                let book = super::snapshot(&self.path, project).map_err(Error::Project)?;
                out.records = notes::find(&book, &needle, ids, MAX + 1)
                    .into_iter()
                    .map(|row| Record {
                        work: row.work,
                        title: row.title,
                        detail: row.text,
                        note: Some(row.source),
                    })
                    .collect();
            }
            Target::Paper | Target::Abstract => {
                let rows = semantic::literal::papers(
                    &self.path,
                    ids,
                    &needle,
                    self.target == Target::Abstract,
                    MAX + 1,
                    stop,
                )?;
                out.records = rows
                    .into_iter()
                    .map(|row| Record {
                        work: row.work,
                        title: row.title,
                        detail: row.detail,
                        note: None,
                    })
                    .collect();
            }
        }
        out.truncated = out.hits.len() > MAX || out.records.len() > MAX;
        out.hits.truncate(MAX);
        out.records.truncate(MAX);
        Ok(out)
    }
}

impl Matches {
    /// Keep distinct passages even if lexical and semantic matches share a page.
    pub fn ranked(&mut self, method: Method, data: semantic::Output) {
        self.log.method = match method {
            Method::Keywords => "BM25",
            Method::Semantic => "Cosine",
            Method::Hybrid if data.fallback.is_some() => "BM25 (hybrid fallback)",
            Method::Hybrid => "BM25 + cosine (RRF k=60)",
        }
        .into();
        self.log.model = data.model.unwrap_or_else(|| "None".into());
        self.log.index_version.push_str(" / search v1");
        self.notice = if let Some(reason) = data.fallback {
            Some(Notice::Fallback(reason))
        } else if method == Method::Keywords {
            None
        } else {
            Some(Notice::Reused(data.reused, data.total))
        };
        self.files = data.files;
        self.truncated = data.rows.len() > MAX;
        for result in data.rows.into_iter().take(MAX) {
            self.ranked_work.insert(result.work);
            let mut reason = Reason {
                direct: result.direct,
                ..Default::default()
            };
            let mut page = None;
            if let Some(evidence) = result.lexical {
                page = evidence.page;
                reason.terms = Some((evidence.score, evidence.terms));
            }
            if let Some(evidence) = result.semantic {
                if let Some(hit) = evidence.page {
                    if let Some(previous) = page.take() {
                        if previous.same_passage(&hit) {
                            page = Some(previous);
                        } else {
                            self.hits.push(previous);
                            self.reasons.push(std::mem::take(&mut reason));
                            page = Some(hit);
                        }
                    } else {
                        page = Some(hit);
                    }
                }
                reason.cosine = Some(evidence.score);
            }
            self.reasons.push(reason);
            if let Some(hit) = page {
                self.hits.push(hit);
            } else {
                self.records.push(Record {
                    work: result.work,
                    title: result.title,
                    detail: result.text,
                    note: None,
                });
            }
        }
    }

    /// One log entry per report regardless of the number of destination passages.
    pub fn works(&self) -> BTreeSet<ReferenceId> {
        self.hits
            .iter()
            .map(|h| h.work_id)
            .chain(self.records.iter().map(|r| r.work))
            .collect()
    }

    /// Number of readable indexed files and total files in the requested scope.
    pub fn coverage(&self) -> (usize, usize) {
        (
            self.files
                .iter()
                .filter(|f| f.state == PdfState::Ready)
                .count(),
            self.files.len(),
        )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::{Scope, SearchField};
    use reference_application::{PdfFilter, SearchSort};

    type Test = Result<(), Box<dyn std::error::Error>>;

    fn input(path: &Path, checked: Vec<ReferenceId>) -> Input<'_> {
        Input {
            path,
            area: Area::Checked,
            target: Target::Paper,
            checked,
            book: None,
            view: None,
            filtered: true,
            similar: None,
            suggest: false,
            force: false,
            method: Some(Method::Hybrid),
            query: Query {
                field: SearchField::Title,
                term: String::new(),
                scope: Scope::All,
                pdf: PdfFilter::All,
                sort: SearchSort::YearDescending,
                offset: 500,
                limit: 1,
                generation: 0,
            },
        }
    }

    fn decode(_: &[u8], _: &AtomicBool) -> Result<Vec<String>, semantic::pdf::Decode> {
        Err(semantic::pdf::Decode::Failed)
    }

    #[test]
    fn a_cancelled_empty_scope_stops_before_opening_the_database() -> Test {
        let request = input(Path::new("no-library"), vec![]).request(
            "sample".into(),
            "2026-01-01".into(),
            "Seed",
        )?;
        assert!(matches!(
            request.run(&AtomicBool::new(true), decode, |_| {}),
            Err(Error::Search(semantic::Failure::Stopped))
        ));
        Ok(())
    }

    #[test]
    fn the_same_scope_and_hybrid_fallback_feed_results_and_history() -> Test {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("papers");
        super::super::samples::seed(&path)?;
        let stop = AtomicBool::new(false);
        let out = input(&path, vec![ReferenceId(2)])
            .request("sample".into(), "2026-01-01".into(), "Seed")?
            .run(&stop, decode, |_| {})?;
        assert_eq!(out.records.len(), 1);
        assert_eq!(out.records[0].work, ReferenceId(2));
        assert_eq!(out.works(), BTreeSet::from([ReferenceId(2)]));
        assert_eq!(out.log.method, "BM25 (hybrid fallback)");
        assert_eq!(out.log.model, "None");
        assert_eq!(out.log.query, "sample");
        assert!(out.log.target.contains("Selection"));
        assert!(out.log.index_version.contains("search v1"));
        assert!(matches!(
            out.notice,
            Some(Notice::Fallback(semantic::Failure::NoModel))
        ));
        let mut empty = input(&path, vec![]);
        empty.method = None;
        let out = empty
            .request("sample".into(), "2026-01-01".into(), "Seed")?
            .run(&stop, decode, |_| {})?;
        assert!(out.works().is_empty());
        Ok(())
    }

    #[test]
    fn pdf_preparation_reports_progress_and_allows_cancellation_without_a_view() -> Test {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("papers");
        super::super::samples::seed(&path)?;
        let mut job = input(&path, vec![ReferenceId(1)]);
        job.target = Target::Pdf;
        job.method = None;
        let stop = AtomicBool::new(false);
        let out = job
            .request(String::new(), "2026-01-01".into(), "Seed")?
            .run(&stop, decode, |p| {
                if matches!(p, Progress::Prepare(None)) {
                    stop.store(true, Ordering::Release);
                }
            });
        assert!(matches!(
            out,
            Err(Error::Search(semantic::Failure::Stopped))
        ));
        Ok(())
    }

    #[test]
    fn interactive_refresh_uses_a_host_decoder_with_owned_state() -> Test {
        use reference_storage::{AttachmentMode, AttachmentRole, SqliteStore};
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("papers");
        super::super::samples::seed(&path)?;
        let file = dir.path().join("source.pdf");
        std::fs::write(&file, b"%PDF-1.7\nbody\n%%EOF")?;
        let work = ReferenceId(1);
        SqliteStore::open_existing(&path)?.attach(
            work,
            &file,
            AttachmentRole::Main,
            AttachmentMode::External,
        )?;
        let mut job = input(&path, vec![work]);
        job.target = Target::Pdf;
        job.method = Some(Method::Keywords);
        let text = String::from("custom extraction");
        let indexing =
            Indexing::with_decoder(Default::default(), move |_, _| Ok(vec![text.clone()]));
        let out = job
            .request("custom".into(), "2026-01-01".into(), "Seed")?
            .run_with_indexing(&AtomicBool::new(false), &indexing, |_| {})?;
        assert_eq!(out.hits.len(), 1);
        Ok(())
    }

    #[test]
    fn perf_q03_pdf_analysis() -> Test {
        use reference_storage::{AttachmentMode, AttachmentRole, SqliteStore};
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("papers");
        super::super::samples::seed(&path)?;
        let mut db = SqliteStore::open_existing(&path)?;
        let file = dir.path().join("source.pdf");
        let mut bytes = b"%PDF-1.5".to_vec();
        bytes.resize(1024 * 1024, b'x');
        std::fs::write(&file, &bytes)?;
        db.attach(
            ReferenceId(1),
            &file,
            AttachmentRole::Main,
            AttachmentMode::External,
        )?;
        let stop = AtomicBool::new(false);
        let search = |term: &str, method: Option<Method>, reader: semantic::pdf::Decoder| {
            let mut job = input(&path, vec![ReferenceId(1)]);
            job.target = Target::Pdf;
            job.method = method;
            job.request(term.into(), "2026-01-01".into(), "Seed")?
                .run(&stop, reader, |_| {})
        };
        let first = search("study", None, |_, _| {
            Ok(vec!["".into(), "study trial".into()])
        })?;
        assert_eq!(first.hits.len(), 1);
        let before = SqliteStore::pdf_digest_totals();
        let mut counts = Vec::new();
        let mut start = before.0;
        for (term, method) in [
            ("study", None),
            ("study", Some(Method::Keywords)),
            ("absent", Some(Method::Keywords)),
        ] {
            let out = search(term, method, |_, _| Err(semantic::pdf::Decode::Stopped))?;
            assert_eq!(out.hits.len(), usize::from(term == "study"));
            if let Some(hit) = out.hits.first() {
                assert_eq!(hit.page, 2);
                assert_eq!(hit.sha256, first.hits[0].sha256);
            }
            let next = SqliteStore::pdf_digest_totals().0;
            counts.push(next - start);
            start = next;
        }
        assert_eq!(counts, [1, 2, 1]);
        let after = SqliteStore::pdf_digest_totals();
        assert_eq!(after.1 - before.1, 4 * 1024 * 1024);
        bytes[100] = b'y';
        let stamp = std::fs::metadata(&file)?.modified()?;
        std::fs::write(&file, &bytes)?;
        std::fs::OpenOptions::new()
            .write(true)
            .open(&file)?
            .set_modified(stamp)?;
        let replaced = search("study", Some(Method::Keywords), |_, _| {
            Ok(vec!["other".into()])
        })?;
        assert!(replaced.hits.is_empty());
        assert_ne!(replaced.files[0].sha256, first.files[0].sha256);
        let runs = super::super::analysis::plot_cycles(&path)?;
        println!(
            "\nPERF_Q03 {{\"analysis_runs\":{runs},\"view_cycles\":3,\"hashes\":{},\"pdf_bytes\":{},\"literal_hashes\":{},\"bm25_hit_hashes\":{},\"bm25_miss_hashes\":{}}}",
            after.0 - before.0,
            after.1 - before.1,
            counts[0],
            counts[1],
            counts[2]
        );
        Ok(())
    }
}
