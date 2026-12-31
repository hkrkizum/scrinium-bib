//! Editing operations for research observations and named views.
use crate::{
    library::Library,
    research::{ResearchError, ResearchStore},
};
use reference_domain::{
    research::{ProjectId, ProjectSpec, ReportId, ResearchEvent, ResearchProject},
    worksheet::{
        Cell, Cells, Evidence, Field, FieldSpec, Observation, Revisions, SavedEvidence, View,
        ViewSpec,
    },
};

/// A reviewed label and the exact observations it may fill.
pub struct ThemeEdit<'a> {
    /// Previously seen destination field, if any.
    pub field: Option<&'a Field>,
    /// Name to use for a new text field.
    pub name: &'a str,
    /// Confirmed members of the proposed group.
    pub members: &'a [ResearchEvent],
    /// User-supplied label.
    pub label: &'a str,
    /// Expected revisions including cleared values.
    pub revisions: &'a Revisions,
}

/// Project-specific storage. All edits must validate the previous state in one transaction.
pub trait WorksheetStore: ResearchStore {
    /// Create a project, initial fields, views and membership together.
    fn start(
        &mut self,
        spec: ProjectSpec,
        reports: &[ReportId],
        fields: &[FieldSpec],
        views: &[ViewSpec],
    ) -> Result<ResearchProject, ResearchError<Self::Error>>;
    /// Enumerate definitions in display order, including hidden fields.
    fn fields(&self, project: ProjectId) -> Result<Vec<Field>, ResearchError<Self::Error>>;
    /// Add or conditionally replace a definition. Reject lossy conversions.
    fn save_field(
        &mut self,
        project: ProjectId,
        previous: Option<&Field>,
        spec: FieldSpec,
    ) -> Result<Field, ResearchError<Self::Error>>;
    /// Read saved layouts in creation order.
    fn views(&self, project: ProjectId) -> Result<Vec<View>, ResearchError<Self::Error>>;
    /// Add or conditionally replace one layout.
    fn save_view(
        &mut self,
        project: ProjectId,
        previous: Option<&View>,
        spec: ViewSpec,
    ) -> Result<View, ResearchError<Self::Error>>;
    /// Remove only the observed version of a layout.
    fn delete_view(&mut self, previous: &View) -> Result<(), ResearchError<Self::Error>>;
    /// Fetch values and revisions only for requested active members on one snapshot.
    fn observations(
        &self,
        project: ProjectId,
        reports: &[ReportId],
    ) -> Result<(Cells, Revisions), ResearchError<Self::Error>>;
    /// Apply one confirmed label only to empty cells, creating a field if necessary.
    /// A stale member, field or cell must roll back the entire selection.
    fn assign_theme(
        &mut self,
        project: ProjectId,
        edit: &ThemeEdit<'_>,
        expected: Option<&reference_domain::project::ProjectRevision>,
    ) -> Result<Field, ResearchError<Self::Error>>;
    /// Change one value after checking membership, definition and observed cell.
    fn set_cell(
        &mut self,
        member: &ResearchEvent,
        field: &Field,
        previous: &Observation,
        value: Cell,
    ) -> Result<(), ResearchError<Self::Error>>;
    /// Confirm a source and its typed observation in one transaction.
    fn save_evidence(
        &mut self,
        member: &ResearchEvent,
        field: &Field,
        previous: &Observation,
        value: Cell,
        source: Evidence,
    ) -> Result<(), ResearchError<Self::Error>>;
    /// Return sources of current observations with fresh file checks.
    fn evidence(
        &self,
        member: &ResearchEvent,
    ) -> Result<Vec<SavedEvidence>, ResearchError<Self::Error>>;
}

impl<S: WorksheetStore> Library<S> {
    /// Install a starter set atomically. View field IDs index the input slice from zero.
    pub fn start_research_project(
        &mut self,
        spec: ProjectSpec,
        reports: &[ReportId],
        fields: &[FieldSpec],
        views: &[ViewSpec],
    ) -> Result<ResearchProject, ResearchError<S::Error>> {
        self.0.start(spec, reports, fields, views)
    }
    /// List all editable fields, including hidden definitions.
    pub fn research_fields(
        &self,
        project: ProjectId,
    ) -> Result<Vec<Field>, ResearchError<S::Error>> {
        self.0.fields(project)
    }
    /// Add a field to all views or update a field after checking every saved observation.
    pub fn save_research_field(
        &mut self,
        project: ProjectId,
        previous: Option<&Field>,
        spec: FieldSpec,
    ) -> Result<Field, ResearchError<S::Error>> {
        self.0.save_field(project, previous, spec)
    }
    /// List the project's named views in creation order.
    pub fn research_views(&self, project: ProjectId) -> Result<Vec<View>, ResearchError<S::Error>> {
        self.0.views(project)
    }
    /// Create a named layout or revise the exact version the user saw.
    pub fn save_research_view(
        &mut self,
        project: ProjectId,
        previous: Option<&View>,
        spec: ViewSpec,
    ) -> Result<View, ResearchError<S::Error>> {
        self.0.save_view(project, previous, spec)
    }
    /// Delete a saved layout, keeping all project data and definitions.
    pub fn delete_research_view(&mut self, previous: &View) -> Result<(), ResearchError<S::Error>> {
        self.0.delete_view(previous)
    }
    /// Read sparse project values. Empty cells and inactive members are omitted.
    pub fn research_cells(
        &self,
        project: ProjectId,
        reports: &[ReportId],
    ) -> Result<Cells, ResearchError<S::Error>> {
        self.0
            .observations(project, reports)
            .map(|(cells, _)| cells)
    }
    /// Read a value and the revision of its evidence together before editing.
    pub fn research_observation(
        &self,
        member: &ResearchEvent,
        field: &Field,
    ) -> Result<Observation, ResearchError<S::Error>> {
        if member.project != field.project {
            return Err(ResearchError::Conflict);
        }
        let (cells, revisions) = self.0.observations(member.project, &[member.report])?;
        Ok(Observation::read(
            &cells,
            &revisions,
            member.report,
            field.id,
        ))
    }
    /// Confirm one user-named group without changing decisions or existing values.
    pub fn assign_theme(
        &mut self,
        project: ProjectId,
        field: Option<&Field>,
        name: &str,
        members: &[ResearchEvent],
        label: &str,
        revisions: &Revisions,
    ) -> Result<Field, ResearchError<S::Error>> {
        if members.is_empty() || label.trim().is_empty() {
            return Err(ResearchError::InvalidValue);
        }
        self.0.assign_theme(
            project,
            &ThemeEdit {
                field,
                name: name.trim(),
                members,
                label: label.trim(),
                revisions,
            },
            None,
        )
    }
    /// Confirm a computed proposal only against the inputs that produced it.
    pub fn confirm_theme(
        &mut self,
        project: ProjectId,
        edit: &ThemeEdit<'_>,
        expected: &reference_domain::project::ProjectRevision,
    ) -> Result<Field, ResearchError<S::Error>> {
        if expected.project != project
            || *edit.revisions != expected.revisions
            || edit
                .members
                .iter()
                .any(|m| m.project != project || !expected.content.contains_key(&m.report))
        {
            return Err(ResearchError::Conflict);
        }
        self.0.assign_theme(project, edit, Some(expected))
    }
    /// Update an observation visible in all views. Pass Empty to clear it.
    pub fn set_research_cell(
        &mut self,
        member: &ResearchEvent,
        field: &Field,
        previous: &Observation,
        value: Cell,
    ) -> Result<(), ResearchError<S::Error>> {
        self.0.set_cell(member, field, previous, value)
    }

    /// Confirm a source against the observed field and membership. A changed
    /// value replaces its evidence, an unchanged one can have several sources.
    /// At the current revision an identical source is a no-op. Every stale
    /// submission is rejected, including a retry of an earlier confirmation.
    pub fn save_research_evidence(
        &mut self,
        member: &ResearchEvent,
        field: &Field,
        previous: &Observation,
        value: Cell,
        source: Evidence,
    ) -> Result<(), ResearchError<S::Error>> {
        self.0.save_evidence(member, field, previous, value, source)
    }

    /// Recheck saved sources for the member before opening an evidence link.
    pub fn research_evidence(
        &self,
        member: &ResearchEvent,
    ) -> Result<Vec<SavedEvidence>, ResearchError<S::Error>> {
        self.0.evidence(member)
    }
}
