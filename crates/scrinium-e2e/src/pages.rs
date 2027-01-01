//! Library page. Only this layer knows coordinates and render conditions.
pub(crate) mod library;
pub(crate) mod manuscripts;
pub(crate) mod output;
pub(crate) mod projects;
pub(crate) mod recovery;
pub(crate) mod research;
pub(crate) mod settings;
pub(crate) mod sidebar;
pub(crate) mod workspace;
pub(crate) mod writing;
use crate::{
    driver::Desktop,
    environment::Result,
    fixtures::{citation_id, read_db, verify_copy},
};
use std::time::Duration;

/// A document expected in the library.
pub struct Work(pub &'static str, pub &'static str);

impl Work {
    fn lookup(&self, path: &std::path::Path) -> Result<Option<String>> {
        let db = read_db(path)?;
        let mut stmt=db.prepare("SELECT w.citation_key, c.token FROM works w LEFT JOIN citation_ids c ON c.work_id=w.id WHERE w.title=?")?;
        let mut rows = stmt.query([self.0])?;
        let Some(row) = rows.next()? else {
            return Ok(None);
        };
        let key: String = row.get(0)?;
        let id = citation_id(&row.get::<_, Vec<u8>>(1)?)?;
        if key != self.1 || rows.next()?.is_some() {
            return Err(format!(
                "expected one {} key {}, observed {key} or duplicates",
                self.0, self.1
            )
            .into());
        }
        Ok(Some(id))
    }
    /// Register through the form. SQLite only observes the committed result.
    pub fn register(&self, d: &Desktop) -> Result<String> {
        self.register_at(d, &d.db)
    }
    /// Register on an isolated secondary library.
    pub fn register_at(&self, d: &Desktop, path: &std::path::Path) -> Result<String> {
        d.wait("registration button", || d.dark(1208, 786, 40, 8, 100))?;
        d.click(1270, 261)?;
        d.type_text(self.0)?;
        d.click(1270, 327)?;
        d.type_text(self.1)?;
        d.click(1294, 793)?;
        d.wait(&format!("saved {}", self.0), || {
            Ok(self.lookup(path)?.is_some())
        })?;
        d.wait("detail preview", || d.dark(1228, 118, 60, 8, 100))?;
        self.lookup(path)?.ok_or_else(|| "missing identity".into())
    }
    /// Verify the title-key-token association was not changed across launches.
    pub fn persisted(&self, d: &Desktop, expected: &str) -> Result {
        let actual = self.lookup(&d.db)?;
        if actual.as_deref() != Some(expected) {
            return Err(format!("expected {expected}, observed {actual:?}").into());
        }
        Ok(())
    }
    /// Search the visible list and copy the top result, rejecting stale data.
    pub fn search(&self, d: &Desktop, expected: &str, timeout: Duration) -> Result {
        const MARKER: &str = "pending";
        d.copy(MARKER)?;
        d.key(&["ctrl+f"])?;
        d.type_text(self.0)?;
        d.key(&["Return"])?;
        let mut actual = String::new();
        let check = d.wait_for("copy after restart", timeout, || {
            d.key(&["ctrl+f", "Down", "ctrl+c"])?;
            actual = d.clipboard()?;
            Ok(verify_copy(MARKER, expected, &actual).is_ok())
        });
        if let Err(e) = check {
            return Err(format!("{e}: expected {expected}, observed {actual:?}").into());
        }
        verify_copy(MARKER, expected, &actual)
    }
}

/// Wait for the library toolbar.
pub fn ready(d: &Desktop) -> Result {
    d.wait("sort control", || d.dark(362, 194, 65, 12, 100))
}
/// Start a second entry.
pub fn new_work(d: &Desktop) -> Result {
    d.click(1535, 91)
}
