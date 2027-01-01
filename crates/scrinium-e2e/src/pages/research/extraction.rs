//! Search, confirm evidence, revisit the source, and reject a changed PDF.
use super::{Study, check, leave, project, rows, visible};
use crate::{
    driver::Desktop,
    environment::Result,
    fixtures::pdf::{scan, study},
};
use rusqlite::{Connection, params};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
};

const PHRASE: &str = "120 participants";

pub(super) fn attach(db: &Connection, path: &Path, role: &str, name: &str, data: &[u8]) -> Result {
    if !data.is_empty() {
        fs::write(path, data)?;
    }
    let digest = data_encoding::HEXLOWER.encode(&Sha256::digest(data));
    let added = db.execute(
        "INSERT INTO attachments(work_id,role,mode,name,path,sha256)
         SELECT id,?,'external',?,?,? FROM works WHERE title='boreal'",
        params![role, name, path.to_str().ok_or("invalid PDF path")?, digest],
    )?;
    check(added == 1, "Expected one linked report")
}

fn prepare(case: &Study) -> Result<PathBuf> {
    let mut db = Connection::open(&case.db)?;
    db.pragma_update(None, "foreign_keys", true)?;
    let tx = db.transaction()?;
    let removed=tx.execute("DELETE FROM research_cells WHERE field_id IN (SELECT id FROM research_fields WHERE position=3)",[])?;
    check(removed == 1, "Missing original sample size")?;
    let pdf = case.folder.join("trial.pdf");
    attach(&tx, &pdf, "main", "trial.pdf", &study(PHRASE))?;
    attach(
        &tx,
        &case.folder.join("scan.pdf"),
        "supplement",
        "scan.pdf",
        &scan(),
    )?;
    attach(&tx, &case.folder.join("lost.pdf"), "other", "lost.pdf", &[])?;
    tx.commit()?;
    Ok(pdf)
}

fn indexed(db: &Connection) -> Result<bool> {
    let coverage=rows::<4>(db,"SELECT a.name,coalesce(i.state,'null'),coalesce(CAST(i.pages AS TEXT),'null'),
        coalesce(CAST(i.blank_pages AS TEXT),'null') FROM attachments a LEFT JOIN pdf_index i ON i.attachment_id=a.id ORDER BY a.name")?;
    let hits = rows::<2>(
        db,
        "SELECT a.name,CAST(p.page AS TEXT) FROM pdf_pages p
        JOIN attachments a ON a.id=p.attachment_id WHERE instr(p.raw,'120 participants')>0",
    )?;
    Ok(coverage
        == [
            ["lost.pdf", "null", "null", "null"],
            ["scan.pdf", "blank", "1", "1"],
            ["trial.pdf", "ready", "5", "0"],
        ]
        && hits == [["trial.pdf", "5"]])
}
fn valid_bounds(text: &str) -> Result<bool> {
    let [left, top, right, bottom]: [f64; 4] = serde_json::from_str(text)?;
    Ok(0.1 < left && left < right && right < 0.8 && 0.14 < top && top < bottom && bottom < 0.4)
}

fn saved(db: &Connection) -> Result<bool> {
    let records=rows::<13>(db,
        "SELECT w.title,CAST(f.position AS TEXT),f.kind,c.state,c.raw,a.name,
                e.digest,CAST(e.page AS TEXT),e.printed,CAST(e.start AS TEXT),CAST(e.stop AS TEXT),e.quote,e.bounds
         FROM research_evidence e JOIN research_cells c USING(project_id,token,field_id)
         JOIN research_fields f ON f.project_id=e.project_id AND f.id=e.field_id
         JOIN citation_ids i ON i.token=e.token JOIN works w ON w.id=i.work_id
         JOIN attachments a ON a.id=e.attachment_id AND a.work_id=w.id")?;
    let [record] = records.as_slice() else {
        return Ok(false);
    };
    let digest = data_encoding::HEXLOWER.encode(&Sha256::digest(study(PHRASE)));
    let start = "Enrolled ".len();
    Ok(record[..12]
        == [
            "boreal",
            "3",
            "number",
            "value",
            "120",
            "trial.pdf",
            &digest,
            "5",
            "S3",
            &start.to_string(),
            &(start + PHRASE.len()).to_string(),
            PHRASE,
        ]
        && valid_bounds(&record[12])?)
}

fn marked(rgb: &[u8]) -> bool {
    rgb.windows(15).any(|row| {
        row == [
            255, 0, 255, 255, 0, 255, 255, 0, 255, 255, 0, 255, 255, 0, 255,
        ]
    })
}
fn selected(rgb: &[u8]) -> bool {
    rgb.as_chunks::<3>()
        .0
        .iter()
        .filter(|p| p[2].saturating_sub(p[0]) > 50)
        .count()
        > 200
}

fn highlight(d: &Desktop) -> Result {
    d.wait("page five", || Ok(marked(&d.pixels(180, 380, 16, 16)?)))?;
    d.wait("highlighted source", || {
        Ok(selected(&d.pixels(435, 380, 170, 20)?))
    })?;
    d.copy("pending")?;
    d.click(1156, 129)?;
    d.copied("selected excerpt", PHRASE)
}

fn sample(d: &Desktop, draft: Option<&str>) -> Result {
    visible(d, "country in matrix", 417, 588)?;
    d.click(433, 414)?;
    visible(d, "open PDF from sample size", 232, 286)?;
    if let Some(text) = draft {
        d.copy(text)?;
        d.key(&["ctrl+a", "ctrl+v"])?;
    }
    d.click(271, 291)
}

fn initial(d: &Desktop, db: &Connection) -> Result {
    let library = project(d, false)?;
    visible(d, "meta-analysis project", 82, 154)?;
    d.click(96, 746)?;
    visible(d, "PDF search form", 367, 58)?;
    d.copy(PHRASE)?;
    d.key(&["ctrl+v", "Return"])?;
    d.wait("page five, image-only scan and broken link", || indexed(db))?;
    visible(d, "PDF-only result", 556, 330)?;
    d.click(498, 259)?;
    visible(d, "no text", 315, 379)?;
    visible(d, "broken link", 315, 427)?;
    d.click(283, 259)?;
    visible(d, "back to PDF result", 556, 330)?;
    d.click(442, 336)?;
    highlight(d)?;
    d.click(49, 169)?;
    visible(d, "pending quote", 1396, 150)?;
    d.click(1320, 438)?;
    visible(d, "sample size candidate", 1277, 194)?;
    d.copy("pending")?;
    d.click(1325, 196)?;
    d.key(&["ctrl+a", "ctrl+c"])?;
    d.copied("proposed sample size", "120")?;
    check(
        !db.prepare("SELECT 1 FROM research_evidence")?.exists([])?
            && !db
                .prepare("SELECT 1 FROM research_cells WHERE raw='120'")?
                .exists([])?,
        "An unconfirmed value was saved",
    )?;
    d.click(1300, 270)?;
    d.type_text("S3")?;
    d.click(1289, 305)?;
    d.wait("confirmed value and page evidence", || saved(db))?;
    visible(d, "confirmed source link", 1362, 375)?;
    d.key(&["Escape"])?;
    visible(d, "return to PDF-only result", 556, 330)?;
    d.key(&["Escape"])?;
    visible(d, "new sample size in table", 1290, 228)?;
    leave(d, &library)
}

/// Verify PDF-only search coverage, highlight coordinates, approval and source replacement.
pub fn extraction(d: &Desktop) -> Result {
    let case = Study::copy(d, "extraction")?;
    let pdf = prepare(&case)?;
    case.run(d, initial)?;
    case.run(d, |d, db| {
        let library = project(d, false)?;
        visible(d, "meta-analysis project", 82, 154)?;
        d.click(346, 96)?;
        sample(d, Some("121"))?;
        highlight(d)?;
        d.key(&["Escape"])?;
        visible(d, "original sample editor", 232, 286)?;
        d.copy("pending")?;
        d.click(256, 202)?;
        d.key(&["ctrl+a", "ctrl+c"])?;
        d.copied("uncommitted sample survives PDF", "121")?;
        check(saved(db)?, "Visiting the PDF changed an observation")?;
        d.key(&["Escape"])?;
        visible(d, "matrix after reading", 417, 588)?;
        fs::write(&pdf, study("180 participants"))?;
        sample(d, None)?;
        d.wait("source needs review", || {
            d.error_visible(1250, 330, 320, 45)
        })?;
        check(
            saved(db)?,
            "PDF replacement changed the saved value or source",
        )?;
        d.key(&["Escape"])?;
        visible(d, "source editor after replacement", 232, 286)?;
        d.key(&["Escape"])?;
        visible(d, "matrix after source change", 417, 588)?;
        leave(d, &library)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_inverted_or_off_page_bounds() -> Result {
        assert!(valid_bounds("[0.22,0.2,0.5,0.3]")?);
        for bad in ["[0.5,0.2,0.22,0.3]", "[0.22,0,0.5,0.3]", "[0.22,0.2,0.5,1]"] {
            assert!(!valid_bounds(bad)?);
        }
        assert!(valid_bounds("[0.1,0.2]").is_err());
        Ok(())
    }
    #[test]
    fn require_the_page_mark_and_highlight() {
        assert!(marked(&[255, 0, 255].repeat(5)));
        assert!(!marked(&[255, 0, 255].repeat(4)));
        assert!(selected(&[35, 120, 180].repeat(201)));
        assert!(!selected(&[35, 120, 180].repeat(200)));
        assert!(!selected(&[180, 120, 35].repeat(201)));
    }
}
