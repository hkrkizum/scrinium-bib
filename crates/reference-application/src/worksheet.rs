//! Editing operations for research observations and named views.
use crate::{
    library::Library,
    research::{ResearchError, ResearchStore},
};
use reference_domain::{
    research::{ProjectId, ProjectSpec, ReportId, ResearchEvent, ResearchProject},
    worksheet::{Cell, Cells, Field, FieldSpec, View, ViewSpec},
};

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
    /// Fetch observations only for requested active members.
    fn cells(
        &self,
        project: ProjectId,
        reports: &[ReportId],
    ) -> Result<Cells, ResearchError<Self::Error>>;
    /// Change one value after checking membership, definition and observed cell.
    fn set_cell(
        &mut self,
        member: &ResearchEvent,
        field: &Field,
        previous: &Cell,
        value: Cell,
    ) -> Result<(), ResearchError<Self::Error>>;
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
        self.0.cells(project, reports)
    }
    /// Update an observation visible in all views. Pass Empty to clear it.
    pub fn set_research_cell(
        &mut self,
        member: &ResearchEvent,
        field: &Field,
        previous: &Cell,
        value: Cell,
    ) -> Result<(), ResearchError<S::Error>> {
        self.0.set_cell(member, field, previous, value)
    }
}
