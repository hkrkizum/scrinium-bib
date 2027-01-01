//! The initial project uses the shared library. Each subsequent study operates
//! on its own SQLite snapshot and uses its own configuration directory.
use crate::{driver::Desktop, environment::Result, fixtures::read_db};
use rusqlite::{Connection, MAIN_DB, backup::NO_PROGRESS};
use std::{fs, path::PathBuf};
mod analysis;
pub use self::analysis::analysis;
mod extraction;
mod screening;
pub use self::extraction::extraction;
mod review;
pub use self::review::review;
pub use self::screening::{appraisal, discovery};

const SCREENED: [[&str; 4]; 2] = [
    ["Lakes", "boreal", "join", ""],
    ["Lakes", "boreal", "include", "eligible"],
];
const CELLS: [[&str; 6]; 2] = [
    ["Lakes", "boreal", "3", "number", "value", "120"],
    ["Lakes", "boreal", "8", "text", "value", "Japan"],
];

fn check(ok: bool, message: &'static str) -> Result {
    if !ok {
        return Err(message.into());
    }
    Ok(())
}

fn rows<const N: usize>(db: &Connection, sql: &str) -> Result<Vec<[String; N]>> {
    let mut statement = db.prepare(sql)?;
    if statement.column_count() != N {
        return Err("unexpected observation shape".into());
    }
    let data = statement.query_map([], |row| {
        let mut values = [const { String::new() }; N];
        for (i, value) in values.iter_mut().enumerate() {
            *value = row.get(i)?;
        }
        Ok(values)
    })?;
    Ok(data.collect::<rusqlite::Result<_>>()?)
}

fn decisions(db: &Connection) -> Result<Vec<[String; 4]>> {
    rows(
        db,
        "SELECT p.name,w.title,e.action,e.note
              FROM research_events e JOIN research_projects p ON e.project_id=p.id
              JOIN citation_ids i ON i.token=e.token JOIN works w ON i.work_id=w.id
              ORDER BY e.seq",
    )
}

fn values(db: &Connection) -> Result<Vec<[String; 6]>> {
    rows(
        db,
        "SELECT p.name,w.title,CAST(f.position AS TEXT),f.kind,c.state,c.raw
              FROM research_cells c JOIN research_projects p ON c.project_id=p.id
              JOIN research_fields f ON c.field_id=f.id AND c.project_id=f.project_id
              JOIN citation_ids i ON i.token=c.token JOIN works w ON i.work_id=w.id
              ORDER BY f.position",
    )
}

struct Study {
    folder: PathBuf,
    db: PathBuf,
}

impl Study {
    fn copy(d: &Desktop, name: &str) -> Result<Self> {
        let folder = d.home().join(name);
        fs::create_dir(&folder)?;
        let db = folder.join("library.sqlite3");
        read_db(&d.db)?.backup(MAIN_DB, &db, NO_PROGRESS)?;
        Ok(Self { folder, db })
    }

    fn run(&self, d: &Desktop, body: impl FnOnce(&Desktop, &Connection) -> Result) -> Result {
        let settings = self.folder.join("settings");
        let config = settings.to_str().ok_or("invalid settings path")?;
        d.start_with_env(Some(&self.db), &[("SCRINIUM_CONFIG_DIR", config)], |d| {
            body(d, &read_db(&self.db)?)
        })
    }
}

fn visible(d: &Desktop, label: &str, x: i32, y: i32) -> Result {
    d.ink(label, x, y, 48, 12)
}

fn project(d: &Desktop, select_second: bool) -> Result<String> {
    visible(d, "research sidebar", 64, 400)?;
    if select_second {
        d.ink("second reference", 500, 290, 80, 12)?;
        d.click(286, 297)?;
        d.ink("checked second reference", 280, 290, 10, 12)?;
    }
    let library = d.window()?;
    d.click(118, 405)?;
    d.wait("research window", || Ok(d.window()? != library))?;
    Ok(library)
}

fn leave(d: &Desktop, library: &str) -> Result {
    d.key(&["Escape"])?;
    d.wait("return to library", || Ok(d.window()? == library))
}

fn paste(d: &Desktop, value: &str) -> Result {
    d.copy(value)?;
    d.key(&["ctrl+v"])
}

fn enter(d: &Desktop, text: &str, y: i32) -> Result {
    paste(d, text)?;
    visible(d, &format!("pasted {text}"), 236, y)
}

fn save_cell(d: &Desktop, x: i32, y: i32, value: &str) -> Result {
    d.click(x, y)?;
    visible(d, "cell editor", 367, 252)?;
    enter(d, value, 199)?;
    d.click(244, 257)
}

fn read_cell(d: &Desktop, label: &str, x: i32, y: i32, expectation: &str) -> Result {
    visible(d, label, x, y)?;
    d.click(x + 8, y + 5)?;
    visible(d, "open observed value", 367, 252)?;
    d.copy("pending")?;
    d.key(&["ctrl+a", "ctrl+c"])?;
    d.copied(label, expectation)?;
    d.key(&["Escape"])?;
    visible(d, label, x, y)
}

fn enroll(d: &Desktop, db: &Connection) -> Result {
    visible(d, "new project button", 72, 58)?;
    d.click(104, 66)?;
    visible(d, "project templates", 804, 239)?;
    enter(d, "Lakes", 94)?;
    d.click(319, 172)?;
    enter(d, "Recovery", 166)?;
    d.click(840, 246)?;
    visible(d, "meta-analysis preview", 609, 275)?;
    // Deselect the proposed paper before creating an empty project.
    d.click(260, 388)?;
    d.click(265, 317)?;
    d.wait("meta-analysis project", || {
        Ok(
            rows::<2>(db, "SELECT name,objective FROM research_projects")?
                == [["Lakes", "Recovery"]],
        )
    })?;
    check(
        decisions(db)?.is_empty(),
        "Creation included an unchecked paper",
    )?;
    check(
        rows::<1>(db, "SELECT kind FROM research_views ORDER BY id")?
            == [["table"], ["board"], ["matrix"]],
        "Missing a project view",
    )?;
    visible(d, "saved research project", 82, 154)?;
    d.click(335, 30)?;
    d.ink("confirm selection", 227, 138, 85, 12)?;
    d.click(276, 69)?;
    d.wait("selected report joined", || {
        Ok(decisions(db)? == SCREENED[..1])
    })?;
    visible(d, "unreviewed paper", 227, 228)?;
    d.click(249, 234)?;
    visible(d, "decision buttons", 333, 205)?;
    d.click(350, 211)?;
    d.wait("exclusion requires a reason", || {
        d.error_visible(220, 830, 226, 53)
    })?;
    check(
        decisions(db)? == SCREENED[..1],
        "Exclusion without a reason was saved",
    )?;
    enter(d, "eligible", 166)?;
    d.click(244, 211)?;
    d.wait("inclusion recorded", || Ok(decisions(db)? == SCREENED))
}

fn customize(d: &Desktop, db: &Connection) -> Result {
    visible(d, "included paper", 227, 228)?;
    save_cell(d, 1310, 234, "120")?;
    d.wait(
        "numeric sample size saved",
        || Ok(values(db)? == CELLS[..1]),
    )?;
    visible(d, "sample size in table", 1290, 228)?;
    d.click(400, 126)?;
    d.wait("sheet moves by 260 pixels", || {
        Ok(d.dark(1030, 228, 29, 12, 100)? && !d.dark(1290, 228, 29, 12, 100)?)
    })?;
    d.click(345, 126)?;
    visible(d, "return to sample column", 1290, 228)?;
    d.click(284, 96)?;
    read_cell(d, "Board", 235, 330, "120")?;
    d.click(346, 96)?;
    read_cell(d, "Matrix", 417, 408, "120")?;
    d.click(432, 30)?;
    visible(d, "field list", 324, 58)?;
    d.click(251, 65)?;
    visible(d, "field types", 476, 133)?;
    enter(d, "Country", 94)?;
    d.click(241, 389)?;
    d.wait("custom field persisted", || {
        Ok(
            rows::<2>(db, "SELECT name,kind FROM research_fields WHERE position=8")?
                == [["Country", "text"]],
        )
    })?;
    visible(d, "add a view", 489, 90)?;
    d.click(514, 95)?;
    visible(d, "layout with custom field", 220, 674)?;
    enter(d, "Report", 122)?;
    d.click(354, 65)?;
    d.click(244, 165)?;
    d.wait("custom matrix persisted", || {
        Ok(rows::<1>(db, "SELECT kind FROM research_views WHERE name='Report'")? == [["matrix"]])
    })?;
    visible(d, "custom row", 418, 588)?;
    save_cell(d, 455, 594, "Japan")?;
    d.wait("country persisted", || Ok(values(db)? == CELLS))?;
    visible(d, "country in matrix", 418, 588)
}

/// Enroll the second work, screen it, customize a view and reopen the project.
pub fn research(d: &Desktop) -> Result {
    d.start(Some(&d.db), |d| {
        let db = read_db(&d.db)?;
        let library = project(d, true)?;
        enroll(d, &db)?;
        customize(d, &db)?;
        leave(d, &library)
    })?;
    d.start(Some(&d.db), |d| {
        let db = read_db(&d.db)?;
        let library = project(d, false)?;
        visible(d, "new project button", 72, 58)?;
        visible(d, "persisted project", 82, 154)?;
        visible(d, "restored table", 1290, 228)?;
        d.click(419, 96)?;
        read_cell(d, "custom country", 418, 588, "Japan")?;
        read_cell(d, "reopened Matrix", 417, 408, "120")?;
        check(
            decisions(&db)? == SCREENED && values(&db)? == CELLS,
            "Research decision or value changed on restart",
        )?;
        leave(d, &library)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decisions_and_values_cannot_be_swapped_or_duplicated() -> Result {
        let db = Connection::open_in_memory()?;
        db.execute_batch(
            "CREATE TABLE research_projects(id, name);
             CREATE TABLE research_events(seq, project_id, token, action, note);
             CREATE TABLE citation_ids(work_id, token);
             CREATE TABLE works(id, title);
             CREATE TABLE research_fields(project_id, id, position, kind);
             CREATE TABLE research_cells(project_id, token, field_id, state, raw);
             INSERT INTO research_projects VALUES(1, 'Lakes');
             INSERT INTO citation_ids VALUES(2, 'id');
             INSERT INTO works VALUES(2, 'boreal');
             INSERT INTO research_events VALUES(1,1,'id','join',''),(2,1,'id','include','eligible');
             INSERT INTO research_fields VALUES(1,9,3,'number'),(1,7,8,'text');
             INSERT INTO research_cells VALUES(1,'id',7,'value','Japan'),(1,'id',9,'value','120');",
        )?;
        assert_eq!(decisions(&db)?, SCREENED);
        assert_eq!(values(&db)?, CELLS);
        db.execute_batch(
            "UPDATE research_cells SET field_id=7;
                          INSERT INTO research_events SELECT * FROM research_events WHERE seq=1;",
        )?;
        assert_ne!(values(&db)?, CELLS);
        assert_ne!(decisions(&db)?, SCREENED);
        Ok(())
    }
}
