//! Bind a research session to a particular physical file.
use super::LocalModel;
use crate::contracts::research::{Failure, Operation, Outcome, Response};
use reference_application::{Library, WorksheetSession};
use reference_domain::{
    ReferenceId,
    research::{ProjectId, ReportId},
};
use reference_services::research;
use reference_storage::{LibraryFile, SqliteStore};
use std::path::{Path, PathBuf};

/// Resolve the current local records in bounded batches.
pub fn candidates(path: &Path, ids: &[ReferenceId]) -> Result<Vec<(ReportId, String)>, Failure> {
    research::candidates(ids, |page| super::records(path, page))
}

/// Kept only across consecutive cell edits in one window. The UI can return
/// this opaque handle but cannot access the connection or alter its contents.
pub struct CellWriter {
    path: PathBuf,
    file: LibraryFile,
    session: WorksheetSession<SqliteStore>,
}

impl CellWriter {
    fn checked(path: &Path, previous: Option<Box<Self>>) -> Result<Box<Self>, Failure> {
        let file = LibraryFile::capture(path).map_err(|_| Failure::Stale)?;
        if let Some(previous) = previous {
            if previous.path != path || previous.file != file {
                return Err(Failure::Stale);
            }
            return Ok(previous);
        }
        let store = SqliteStore::open_existing(path).map_err(|_| Failure::Storage)?;
        if LibraryFile::capture(path).map_err(|_| Failure::Stale)? != file {
            return Err(Failure::Stale);
        }
        Ok(Box::new(Self {
            path: path.to_owned(),
            file,
            session: WorksheetSession::new(store),
        }))
    }
}

pub fn execute(
    path: &Path,
    active: Option<ProjectId>,
    action: Operation,
    writer: &mut Option<Box<CellWriter>>,
) -> Result<Outcome<Response>, Failure> {
    let previous = writer.take();
    let connection = match action {
        Operation::Cell(edit, value, source) => {
            if Some(edit.event.project) != active {
                return Err(Failure::Stale);
            }
            let mut current = CellWriter::checked(path, previous)?;
            let outcome = research::save_cell(
                &mut current.session,
                active,
                &edit,
                value,
                source.map(|e| *e),
            )?;
            if matches!(outcome, Outcome::Saved(_)) {
                *writer = Some(current);
            }
            return Ok(outcome);
        }
        Operation::Select | Operation::Open(_) | Operation::History(_) | Operation::Past => {
            SqliteStore::reader(path)
        }
        _ => SqliteStore::open_existing(path),
    };
    let mut lib = Library::new(connection.map_err(|_| Failure::Storage)?);
    research::execute(
        &mut lib,
        active,
        action,
        |model| model.verify(path),
        |ids| super::records(path, ids),
    )
}
