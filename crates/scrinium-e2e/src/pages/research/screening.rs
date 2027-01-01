//! Search and structured appraisal observations on independent research copies.
use super::{Study, check, decisions, leave, paste, project, rows, values, visible};
use crate::{driver::Desktop, environment::Result};
use rusqlite::Connection;

fn filled(d: &Desktop, values: &[&str]) -> Result {
    for (i, value) in values.iter().enumerate() {
        field(d, i32::try_from(i)?, value)?;
    }
    Ok(())
}

fn field(d: &Desktop, index: i32, value: &str) -> Result {
    d.click(256 + 685 * (index % 2), 203 + 67 * (index / 2))?;
    d.key(&["ctrl+a"])?;
    d.type_text(value)
}

fn measures(db: &Connection) -> Result<Vec<[String; 5]>> {
    rows(
        db,
        "SELECT arm,timepoint,outcome,value,unit FROM research_appraisals WHERE arm IS NOT NULL ORDER BY id",
    )
}
fn bias(db: &Connection) -> Result<Vec<[String; 6]>> {
    rows(
        db,
        "SELECT method,version,target,domain,judgement,reason FROM research_appraisals WHERE method IS NOT NULL ORDER BY id",
    )
}

/// Correct a zero-valued estimate and delete it without losing an independent risk judgment.
pub fn appraisal(d: &Desktop) -> Result {
    Study::copy(d, "appraisal")?.run(d, |d, db| {
        let library = project(d, false)?;
        visible(d, "included paper", 227, 228)?;
        d.click(249, 234)?;
        visible(d, "full-text review", 607, 418)?;
        d.click(621, 425)?;
        visible(d, "appraisals", 600, 98)?;
        d.click(258, 104)?;
        visible(d, "estimate fields", 910, 232)?;
        let mut measurement = ["Intervention", "Baseline", "Score", "0", "pts"];
        filled(d, &measurement)?;
        d.click(245, 435)?;
        d.wait("measurement saved", || Ok(measures(db)? == [measurement]))?;
        visible(d, "edit estimate", 295, 182)?;
        d.click(307, 187)?;
        visible(d, "recorded estimate", 910, 232)?;
        field(d, 3, "12")?;
        d.click(246, 436)?;
        measurement[3] = "12";
        d.wait("estimate corrected", || Ok(measures(db)? == [measurement]))?;
        visible(d, "add risk", 360, 98)?;
        d.click(390, 104)?;
        visible(d, "risk reason", 910, 299)?;
        let risk = ["Local", "v2", "Score", "Missing", "Low", "Complete"];
        filled(d, &risk)?;
        d.click(246, 436)?;
        d.wait("risk saved", || Ok(bias(db)? == [risk]))?;
        visible(d, "saved risk", 238, 332)?;
        d.click(358, 188)?;
        visible(d, "confirm delete", 233, 208)?;
        d.click(243, 215)?;
        d.wait("delete measurement", || Ok(measures(db)?.is_empty()))?;
        visible(d, "remaining risk", 339, 182)?;
        check(
            bias(db)? == [risk],
            "Removing a measurement changed the risk judgment",
        )?;
        d.key(&["Escape"])?;
        visible(d, "included paper after appraisal", 227, 228)?;
        leave(d, &library)
    })
}

fn capture(d: &Desktop, scope: i32) -> Result {
    d.click(scope, 96)?;
    d.click(245, 195)?;
    d.wait("BM25 search results", || {
        Ok(d.dark(470, 222, 48, 12, 100)? && !d.error_visible(220, 801, 226, 53)?)
    })?;
    d.click(484, 229)
}

/// Switch from missing semantic weights to BM25. Only project results may enter the review log.
pub fn discovery(d: &Desktop) -> Result {
    Study::copy(d, "research-discovery")?.run(d, |d, db| {
        let before = (decisions(db)?, values(db)?);
        let library = project(d, false)?;
        visible(d, "included paper", 227, 228)?;
        d.click(90, 744)?;
        visible(d, "search targets", 366, 58)?;
        d.click(327, 64)?;
        d.click(305, 155)?;
        let query = "alpine boreal";
        paste(d, query)?;
        d.click(470, 195)?;
        d.click(245, 195)?;
        d.wait("missing model explained", || {
            d.error_visible(220, 801, 226, 53)
        })?;
        d.click(407, 195)?;
        capture(d, 269)?;
        d.wait("refuse outside-project results", || {
            d.error_visible(220, 801, 226, 53)
        })?;
        check(
            !db.prepare("SELECT 1 FROM review_batches")?.exists([])?,
            "Outside-project search was saved",
        )?;
        capture(d, 445)?;
        visible(d, "captured project search", 349, 370)?;
        d.click(242, 65)?;
        let sql = "SELECT b.query,b.target,b.method,b.model,w.title
                   FROM review_batches b LEFT JOIN review_records r ON r.batch_id=b.id
                   LEFT JOIN citation_ids i ON i.token=r.token LEFT JOIN works w ON w.id=i.work_id";
        d.wait("only boreal in the BM25 log", || {
            Ok(
                rows::<5>(db, sql)?
                    == [[query, "Bibliography / Project", "BM25", "None", "boreal"]],
            )
        })?;
        visible(d, "sample size in project table", 1290, 228)?;
        leave(d, &library)?;
        check(
            before == (decisions(db)?, values(db)?)
                && !db.prepare("SELECT 1 FROM review_decisions")?.exists([])?,
            "Searching changed decisions or extracted values",
        )
    })
}
