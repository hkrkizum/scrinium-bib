//! Full-text decisions and PRISMA exports.
use super::{Study, check, leave, paste, project, rows, visible};
use crate::{driver::Desktop, environment::Result};
use rusqlite::Connection;

fn flow(tsv: &str) -> Result {
    let counts = tsv
        .lines()
        .skip(1)
        .map(|line| -> Result<u32> {
            Ok(line
                .rsplit_once('\t')
                .ok_or("missing flow column")?
                .1
                .parse()?)
        })
        .collect::<Result<Vec<_>>>()?;
    check(
        counts.len() >= 4 && counts.starts_with(&[2, 1]) && counts.ends_with(&[1, 1]),
        "Expected one study with two search records",
    )
}

fn diagram(svg: &str) -> Result {
    let xml = roxmltree::Document::parse(svg)?;
    check(
        xml.root_element().tag_name().name() == "svg",
        "Expected a standalone flow diagram",
    )
}

fn records(db: &Connection) -> Result<Vec<[String; 3]>> {
    rows(
        db,
        "SELECT source,query,CAST(duplicate AS TEXT) FROM review_batches b
             JOIN review_records r ON r.batch_id=b.id ORDER BY b.id,r.ordinal",
    )
}

fn history(db: &Connection) -> Result<Vec<[String; 3]>> {
    rows(
        db,
        "SELECT decision,reason,study FROM review_decisions ORDER BY id",
    )
}

fn screen(d: &Desktop, db: &Connection) -> Result {
    visible(d, "initial report", 227, 228)?;
    d.click(249, 234)?;
    visible(d, "full-text decision", 330, 382)?;
    d.click(351, 388)?;
    d.wait("full-text exclusion requires a reason", || {
        d.error_visible(220, 801, 226, 53)
    })?;
    check(
        history(db)?.is_empty(),
        "Missing exclusion reason was accepted",
    )?;
    d.click(414, 388)?;
    let first = ["unavailable", "", ""];
    d.wait("not retrieved", || Ok(history(db)? == [first]))?;
    visible(d, "reopen report", 227, 228)?;
    d.click(249, 234)?;
    visible(d, "reconsider decision", 330, 382)?;
    d.click(310, 312)?;
    paste(d, "Study-01")?;
    d.click(244, 388)?;
    d.wait("retain prior decision", || {
        Ok(history(db)? == [first, ["include", "", "Study-01"]])
    })?;
    visible(d, "reviewed report", 227, 228)?;
    d.click(825, 30)?;
    visible(d, "search log", 255, 60)?;
    d.click(261, 65)?;
    visible(d, "new search", 910, 90)?;
    paste(d, "Medline")?;
    d.click(326, 190)?;
    paste(d, "boreal")?;
    d.click(250, 396)?;
    visible(d, "one paper selected", 348, 430)?;
    d.click(322, 435)?;
    d.ink("duplicate occurrence", 404, 430, 28, 12)?;
    d.click(245, 65)?;
    d.wait("two source records", || {
        Ok(records(db)? == [["Medline", "boreal", "0"], ["Medline", "boreal", "1"]])
    })
}

fn dashboard(d: &Desktop) -> Result {
    visible(d, "dashboard", 920, 25)?;
    d.click(940, 30)?;
    visible(d, "view dashboard", 360, 60)?;
    d.click(420, 64)?;
    visible(d, "flow diagram", 658, 60)?;
    d.copy("pending")?;
    d.click(550, 64)?;
    d.wait("tabular flow", || {
        Ok(d.clipboard()?.matches('\t').count() > 30)
    })?;
    flow(&d.clipboard()?)?;
    d.copy("pending")?;
    d.click(650, 64)?;
    d.wait("SVG flow", || Ok(d.clipboard()?.contains("<svg")))?;
    diagram(&d.clipboard()?)?;
    d.click(302, 132)?;
    visible(d, "duplicate record source", 406, 221)?;
    d.click(364, 154)?;
    visible(d, "drill down to study", 239, 306)?;
    d.click(301, 312)?;
    d.key(&["ctrl+a", "ctrl+c"])?;
    d.copied("restored study ID", "Study-01")?;
    d.key(&["Escape"])?;
    visible(d, "return to project", 227, 228)
}

/// Verify the screening ledger and copy both PRISMA representations from the real dashboard.
pub fn review(d: &Desktop) -> Result {
    Study::copy(d, "research-review")?.run(d, |d, db| {
        let library = project(d, false)?;
        screen(d, db)?;
        dashboard(d)?;
        d.click(90, 744)?;
        visible(d, "search scopes", 366, 58)?;
        d.click(327, 64)?;
        d.click(305, 155)?;
        paste(d, "boreal")?;
        d.key(&["Return"])?;
        visible(d, "log search results", 405, 222)?;
        d.key(&["ctrl+a"])?;
        paste(d, "other")?;
        d.click(420, 229)?;
        visible(d, "captured search", 382, 122)?;
        d.click(242, 65)?;
        d.wait("preserve executed query", || {
            Ok(records(db)?
                == [
                    ["Medline", "boreal", "0"],
                    ["Medline", "boreal", "1"],
                    ["Scrinium Bib", "boreal", "1"],
                ])
        })?;
        visible(d, "saved search", 227, 228)?;
        leave(d, &library)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_incomplete_exports_and_non_svg_xml() {
        assert!(flow("heading\nA\t2\nB\t1\nC\t1\nD\t1").is_ok());
        assert!(flow("heading\nA\t2\nB\t1").is_err());
        assert!(flow("heading\nA\t2\nB\t1\nC\t1\nD\t0").is_err());
        assert!(diagram("<svg xmlns='http://www.w3.org/2000/svg'/>").is_ok());
        assert!(diagram("<div><svg/></div>").is_err());
        assert!(diagram("<svg>").is_err());
    }
}
