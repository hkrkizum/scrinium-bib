//! A project query needs no registration or editing capabilities.
use reference_application::{Library, ResearchError, ResearchSnapshotReader};
use reference_domain::{
    project::{ProjectData, ProjectScope, ResearchSnapshot},
    research::{ProjectId, ProjectSpec, ResearchProject},
};

struct ReadOnly;

impl ResearchSnapshotReader for ReadOnly {
    type Error = std::convert::Infallible;
    fn snapshot(&self, project: ProjectId) -> Result<ResearchSnapshot, ResearchError<Self::Error>> {
        if project != ProjectId([1; 16]) {
            return Err(ResearchError::NotFound);
        }
        ResearchSnapshot::new(ProjectData {
            project: ResearchProject {
                id: project,
                spec: ProjectSpec::new("Empty", "").ok_or(ResearchError::InvalidValue)?,
            },
            rows: vec![],
            fields: vec![],
            views: vec![],
            review: Default::default(),
            cells: Default::default(),
            revisions: Default::default(),
            content: Default::default(),
        })
        .ok_or(ResearchError::InvalidValue)
    }
}

#[test]
fn read_only_project_does_not_require_a_library_writer() -> Result<(), Box<dyn std::error::Error>> {
    let lib = Library::new(ReadOnly);
    let snapshot = lib.research_snapshot(ProjectId([1; 16]))?;
    assert!(snapshot.select(ProjectScope::All, None).is_empty());
    assert!(matches!(
        lib.research_snapshot(ProjectId([2; 16])),
        Err(ResearchError::NotFound)
    ));
    Ok(())
}
