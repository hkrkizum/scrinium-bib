//! One shared projection per research session. A view change cannot extend the
//! lifetime of an obsolete request. The cache never owns a database or model.
use super::{Failure, ModelSelection, ScopeStamp, scoped};
use crate::services::semantic::atlas::{self, Job, Output, Space};
use reference_domain::{
    ReferenceId,
    analysis::{Point, connections, label},
    project::ResearchSnapshot,
    research::ResearchRow,
    worksheet::ViewKind,
};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, Weak},
};

#[derive(PartialEq, Eq)]
struct Input {
    path: PathBuf,
    scope: Arc<ScopeStamp>,
    ids: Vec<ReferenceId>,
    job: Job,
    lexical: bool,
}

struct Plot {
    model: ModelSelection,
    space: Space,
    points: Arc<[Point]>,
}

struct Slot {
    input: Input,
    completed: Mutex<Option<Plot>>,
    #[cfg(test)]
    runs: std::sync::atomic::AtomicUsize,
}

#[derive(Default)]
pub(crate) struct Session {
    latest: Option<Arc<Slot>>,
    live: Arc<()>,
}

pub(crate) struct Request {
    slot: Arc<Slot>,
    live: Weak<()>,
}

impl Session {
    pub(crate) fn cancel(&mut self) {
        self.live = Arc::new(());
    }

    pub(crate) fn prepare(
        &mut self,
        path: &Path,
        book: &ResearchSnapshot,
        rows: &[ResearchRow],
        kind: ViewKind,
        lexical: bool,
        groups: usize,
    ) -> Option<Request> {
        let job = match kind {
            ViewKind::Network => Job::Graph(connections(book, rows)),
            ViewKind::Duplicates => Job::Pairs,
            ViewKind::Priority | ViewKind::Map | ViewKind::Themes => Job::Plot {
                labels: rows.iter().map(label).collect(),
                groups,
            },
            _ => {
                self.cancel();
                return None;
            }
        };
        let input = Input {
            path: path.to_owned(),
            scope: Arc::new(ScopeStamp::capture(book, true)),
            ids: rows.iter().map(|r| r.work).collect(),
            lexical: lexical || matches!(job, Job::Graph(_)),
            job,
        };
        let slot = if let Some(last) = &self.latest
            && last.input == input
        {
            last.clone()
        } else {
            self.cancel();
            let slot = Arc::new(Slot {
                input,
                completed: Mutex::new(None),
                #[cfg(test)]
                runs: Default::default(),
            });
            self.latest = Some(slot.clone());
            slot
        };
        Some(Request {
            slot,
            live: Arc::downgrade(&self.live),
        })
    }
}

impl Request {
    pub(crate) fn run(&self) -> Result<(Output, Arc<ScopeStamp>, ModelSelection), Failure> {
        let stopped = || self.live.strong_count() == 0;
        if stopped() {
            return Err(Failure::Stale);
        }
        let input = &self.slot.input;
        let path = &input.path;
        // Identical in-flight requests serialize here, never on the UI thread.
        let mut completed = self.slot.completed.lock().map_err(|_| Failure::Storage)?;
        if stopped() {
            return Err(Failure::Stale);
        }
        let (output, model) = scoped(
            path,
            Some(&input.scope),
            |e| e,
            || {
                let model = ModelSelection::capture(path, input.lexical)?;
                let output = if let Some(plot) = completed.as_ref().filter(|p| p.model == model) {
                    Output::Plot {
                        space: plot.space.clone(),
                        points: plot.points.clone(),
                    }
                } else {
                    *completed = None;
                    #[cfg(test)]
                    self.slot
                        .runs
                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    atlas::compute_while(path, &input.ids, &input.job, input.lexical, &stopped)
                        .map_err(|_| {
                            if stopped() {
                                Failure::Stale
                            } else {
                                Failure::Storage
                            }
                        })?
                };
                model.verify(path)?;
                Ok((output, model))
            },
        )?;
        if stopped() {
            return Err(Failure::Stale);
        }
        // Incomplete vector coverage can change during background preparation.
        if completed.is_none()
            && let Output::Plot { space, points } = &output
            && !matches!(space, Space::Incomplete)
        {
            *completed = Some(Plot {
                space: space.clone(),
                points: points.clone(),
                model: model.clone(),
            });
        }
        Ok((output, input.scope.clone(), model))
    }
}

#[cfg(test)]
pub(super) fn plot_cycles(path: &Path) -> Result<usize, Box<dyn std::error::Error>> {
    use reference_application::Library;
    use reference_domain::{
        research::{ProjectSpec, ReportId},
        worksheet::ViewSpec,
    };
    use reference_storage::SqliteStore;
    let reports = super::test_records(path)?
        .iter()
        .map(|r| ReportId::of(&r.citation_key).ok_or("report"))
        .collect::<Result<Vec<_>, _>>()?;
    let mut library = Library::new(SqliteStore::open_existing(path)?);
    let project = library.start_research_project(
        ProjectSpec::new("Views", "").ok_or("spec")?,
        &reports,
        &[],
        &[],
    )?;
    let book = library.research_snapshot(project.id)?;
    let mut session = Session::default();
    let mut points = None;
    let mut ids = None;
    for _ in 0..3 {
        for kind in [
            ViewKind::Table,
            ViewKind::Board,
            ViewKind::Matrix,
            ViewKind::Map,
            ViewKind::Themes,
            ViewKind::Priority,
        ] {
            let rows = book.visible(&ViewSpec::new("View", kind));
            assert_eq!(rows.len(), 2);
            let order = rows.iter().map(|r| r.work).collect::<Vec<_>>();
            assert_eq!(&order, ids.get_or_insert_with(|| order.clone()));
            let request = session.prepare(path, &book, &rows, kind, true, 2);
            if matches!(kind, ViewKind::Table | ViewKind::Board | ViewKind::Matrix) {
                assert!(request.is_none());
                continue;
            }
            let output = request.ok_or("missing request")?.run()?.0;
            let Output::Plot { points: next, .. } = output else {
                return Err("missing plot".into());
            };
            assert_eq!(next.len(), rows.len());
            assert!(Arc::ptr_eq(
                &next,
                points.get_or_insert_with(|| next.clone())
            ));
        }
    }
    let runs = session
        .latest
        .as_ref()
        .ok_or("slot")?
        .runs
        .load(std::sync::atomic::Ordering::Relaxed);
    assert_eq!(runs, 1);
    // Coalesce matching requests and supersede the old job on a changed input.
    let prepare = |session: &mut Session, rows: &[ResearchRow], lexical: bool, groups: usize| {
        session
            .prepare(path, &book, rows, ViewKind::Map, lexical, groups)
            .ok_or("plot")
    };
    let first = prepare(&mut session, &book.rows, true, 3)?;
    let joined = prepare(&mut session, &book.rows, true, 3)?;
    assert!(Arc::ptr_eq(&first.slot, &joined.slot));
    let changed = prepare(&mut session, &book.rows, false, 3)?;
    assert!(matches!(joined.run(), Err(Failure::Stale)));
    let mut reversed = book.rows.clone();
    reversed.reverse();
    let next = prepare(&mut session, &reversed, false, 3)?;
    assert!(matches!(changed.run(), Err(Failure::Stale)));
    drop(session);
    assert!(matches!(next.run(), Err(Failure::Stale)));
    Ok(runs)
}
