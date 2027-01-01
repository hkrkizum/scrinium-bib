//! The active report set and its project-local review and worksheet.
//! History can mention inactive reports but cannot make them current again.
use crate::{
    research::{ReportId, ResearchAction, ResearchProject, ResearchRow},
    review::{Flow, Review},
    worksheet::{Cell, Cells, Field, Revisions, View, ViewSpec},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Deref,
    sync::Arc,
};

/// Fingerprints of the bibliography and current decisions used by an analysis.
pub type ContentStamps = BTreeMap<ReportId, [u8; 32]>;

/// A single coherent read, before checking project ownership and identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectData {
    /// Project identity and objective at the time of the read.
    pub project: ResearchProject,
    /// One latest active event for each report, ordered by immutable ID.
    pub rows: Vec<ResearchRow>,
    /// All definitions, including hidden fields.
    pub fields: Vec<Field>,
    /// Saved layouts, in creation order.
    pub views: Vec<View>,
    /// Sparse observations of active reports.
    pub cells: Cells,
    /// Revisions for observations and previously cleared cells.
    pub revisions: Revisions,
    /// All search records and full-text decisions, including past memberships.
    pub review: Review,
    /// Inputs for detecting stale results without retaining every abstract.
    pub content: ContentStamps,
}

/// Inputs to a computed proposal, excluding the full text of each observation.
/// An edit that can change the visible set invalidates the proposal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectRevision {
    /// Owning project.
    pub project: crate::research::ProjectId,
    /// All active reports and their current bibliography and decisions.
    pub content: ContentStamps,
    /// Definitions used to interpret values and filters.
    pub fields: Vec<Field>,
    /// Saved layouts and their selection rules.
    pub views: Vec<View>,
    /// Sparse versions including cleared cells and evidence-only edits.
    pub revisions: Revisions,
}

/// Immutable project inputs shared across observation-only changes.
#[derive(Debug, PartialEq, Eq)]
pub struct ProjectInputs {
    /// Project identity and objective.
    pub project: ResearchProject,
    /// Active membership and screening results.
    pub rows: Vec<ResearchRow>,
    /// Definitions including hidden fields.
    pub fields: Vec<Field>,
    /// Saved layouts.
    pub views: Vec<View>,
    /// Complete review history.
    pub review: Review,
    /// Fingerprints of current reports.
    pub content: ContentStamps,
}

/// An observation edit replaces the sparse maps. Bibliography, layouts and
/// decision history remain shared even while another view holds the old state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorksheetData {
    inputs: Arc<ProjectInputs>,
    /// Active observations.
    pub cells: Cells,
    /// Observation and evidence versions.
    pub revisions: Revisions,
}

impl Deref for WorksheetData {
    type Target = ProjectInputs;

    fn deref(&self) -> &Self::Target {
        &self.inputs
    }
}

/// An immutable, validated project. Read access never grants permission to write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResearchSnapshot(WorksheetData);

impl Deref for ResearchSnapshot {
    type Target = WorksheetData;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// The scope is explicit even when the caller supplies no list of report IDs.
#[derive(Clone, Copy, Debug)]
pub enum ProjectScope<'a> {
    /// Every active report in this project.
    All,
    /// The complete filtered and sorted view, before pagination.
    Visible(&'a ViewSpec),
    /// Passed title and abstract screening.
    Included,
    /// Included at full-text review under the current first decision.
    Final,
}

impl ResearchSnapshot {
    /// Reject mixed projects, duplicate identities, detached observations and
    /// incomplete revision data before any report is offered to a caller.
    pub fn new(data: ProjectData) -> Option<Self> {
        let project = data.project.id;
        let mut works = BTreeSet::new();
        if !data
            .content
            .keys()
            .copied()
            .eq(data.rows.iter().map(|r| r.latest.report))
            || data.rows.iter().any(|r| {
                r.latest.project != project
                    || r.latest.action == ResearchAction::Removed
                    || !works.insert(r.work)
            })
        {
            return None;
        }
        let mut fields = BTreeMap::new();
        let mut views = BTreeSet::new();
        if data.fields.iter().any(|f| {
            f.project != project || !f.spec.is_valid() || fields.insert(f.id, &f.spec).is_some()
        }) || data
            .views
            .iter()
            .any(|v| v.project != project || !views.insert(v.id) || !v.spec.is_valid(&data.fields))
        {
            return None;
        }
        if data.revisions.iter().any(|((report, field), revision)| {
            *revision <= 0 || !data.content.contains_key(report) || !fields.contains_key(field)
        }) || data.cells.iter().any(|(key, value)| {
            *value == Cell::Empty
                || !data.revisions.contains_key(key)
                || !fields.get(&key.1).is_some_and(|f| f.accepts(value))
        }) {
            return None;
        }
        let ProjectData {
            project,
            rows,
            fields,
            views,
            cells,
            revisions,
            review,
            content,
        } = data;
        let inputs = Arc::new(ProjectInputs {
            project,
            rows,
            fields,
            views,
            review,
            content,
        });
        Some(Self(WorksheetData {
            inputs,
            cells,
            revisions,
        }))
    }

    /// Apply a single committed observation when the caller has established
    /// that no other data changed. Reject stale membership and field versions.
    pub fn refresh_observation(
        &mut self,
        event: &crate::research::ResearchEvent,
        field: &Field,
        next: crate::worksheet::Observation,
    ) -> bool {
        let key = (event.report, field.id);
        if !self
            .rows
            .binary_search_by_key(&event.report, |r| r.latest.report)
            .is_ok_and(|i| self.rows[i].latest == *event)
            || !self.fields.contains(field)
            || !field.spec.accepts(&next.value)
            || next.revision < 0
        {
            return false;
        }
        let prior = crate::worksheet::Observation::read(
            &self.cells,
            &self.revisions,
            event.report,
            field.id,
        );
        if next.revision <= prior.revision {
            return next == prior;
        }
        self.0.revisions.insert(key, next.revision);
        if next.value == Cell::Empty {
            self.0.cells.remove(&key);
        } else {
            self.0.cells.insert(key, next.value);
        }
        true
    }

    /// Capture a revision before scheduling a potentially long computation.
    pub fn revision(&self) -> ProjectRevision {
        ProjectRevision {
            project: self.project.id,
            content: self.content.clone(),
            fields: self.fields.clone(),
            views: self.views.clone(),
            revisions: self.revisions.clone(),
        }
    }

    /// Project-wide PRISMA, independent of filters, grouping or page position.
    pub fn flow(&self) -> Flow {
        self.review.flow(&self.rows)
    }

    /// Intersect the scope with optional allowed IDs. An explicit empty list
    /// never falls back to all reports. Unknown and inactive IDs cannot enter.
    pub fn select(
        &self,
        scope: ProjectScope<'_>,
        allowed: Option<&[ReportId]>,
    ) -> Vec<ResearchRow> {
        let allowed = allowed.map(|ids| ids.iter().copied().collect::<BTreeSet<_>>());
        let selected = match scope {
            ProjectScope::Included => Some(self.flow().sought),
            ProjectScope::Final => Some(self.flow().included),
            _ => None,
        };
        // Flow follows report order, so both sorted selections support lookup by ID.
        let mut rows: Vec<_> = self
            .rows
            .iter()
            .filter(|r| {
                let id = r.latest.report;
                allowed.as_ref().is_none_or(|ids| ids.contains(&id))
                    && selected
                        .as_ref()
                        .is_none_or(|ids| ids.binary_search(&id).is_ok())
            })
            .cloned()
            .collect();
        if let ProjectScope::Visible(spec) = scope {
            if !spec.is_valid(&self.fields) {
                return Vec::new();
            }
            spec.apply(&mut rows, &self.fields, &self.cells);
        }
        rows
    }

    /// Rows used by every layout, including analysis and distribution views.
    pub fn visible(&self, spec: &ViewSpec) -> Vec<ResearchRow> {
        self.select(ProjectScope::Visible(spec), None)
    }
}
