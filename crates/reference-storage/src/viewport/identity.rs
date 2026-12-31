use super::{Path, ReferenceId, Result, SqliteStore};

impl SqliteStore {
    /// Stream active public citation IDs on a read-only connection. Portable
    /// reviews never load abstracts, attachments or unselected private fields.
    pub fn visit_identities(
        path: &Path,
        mut visit: impl FnMut(ReferenceId, &str, &str, Option<&str>, Option<&str>),
    ) -> Result<()> {
        let reader = Self::selection_reader(path)?;
        let mut query = reader.db.prepare(
            "SELECT w.id, c.token, w.title, w.doi, d.pmid
             FROM works w LEFT JOIN citation_ids c ON c.work_id=w.id
             LEFT JOIN work_details d ON d.work_id=w.id
             WHERE NOT EXISTS (SELECT 1 FROM trash t WHERE t.work_id=w.id)",
        )?;
        let mut rows = query.query([])?;
        while let Some(row) = rows.next()? {
            let key = reference_domain::citation_id(row.get(1)?);
            let title: String = row.get(2)?;
            let doi: Option<String> = row.get(3)?;
            let pmid: Option<String> = row.get(4)?;
            visit(
                ReferenceId(row.get(0)?),
                &key,
                &title,
                doi.as_deref(),
                pmid.as_deref(),
            );
        }
        Ok(())
    }
}
