//! Exercise exploratory analyses without applying suggestions implicitly.
use super::{Study, check, decisions, extraction::attach, leave, paste, project, values, visible};
use crate::{driver::Desktop, environment::Result, fixtures::pdf::scan};
use rusqlite::{Connection, params, types::Value};
use serde_json::json;

fn prepare(case: &Study) -> Result {
    let mut db = Connection::open(&case.db)?;
    db.pragma_update(None, "foreign_keys", true)?;
    let tx = db.transaction()?;
    tx.execute_batch(
        "INSERT INTO works(citation_key,kind,title) VALUES('hill','article-journal','Boreal!');
         INSERT INTO work_details(work_id,abstract_text)
             SELECT id,'Forest recovery' FROM works WHERE title='Boreal!';
         UPDATE works SET doi='10.1234/b' WHERE title='boreal';
         INSERT INTO work_metadata(work_id,position,name,value)
             SELECT id,0,'cited-doi','10.1234/b' FROM works WHERE title='alpine';
         INSERT INTO authors(work_id,position,family,given_name)
             SELECT id,0,'Wood','Robin' FROM works WHERE title IN ('alpine','boreal');
         INSERT INTO authors(work_id,position,family,given_name)
             SELECT id,1,'Snow','Chris' FROM works WHERE title='alpine';",
    )?;
    for (title, action, note) in [
        ("alpine", "join", ""),
        ("alpine", "exclude", "Mountain habitat"),
        ("Boreal!", "join", ""),
    ] {
        let count = tx.execute(
            "INSERT INTO research_events(project_id,token,action,note)
             SELECT p.id,i.token,?,? FROM research_projects p CROSS JOIN works w
             JOIN citation_ids i ON w.id=i.work_id WHERE p.name='Lakes' AND w.title=?",
            params![action, note, title],
        )?;
        check(count == 1, "Expected one report for the analysis fixture")?;
    }
    // Keep the thumbnail on card three, independent of random citation tokens.
    let data: String = tx.query_row(
        "SELECT layout FROM research_views WHERE kind='table'",
        [],
        |row| row.get(0),
    )?;
    let mut layout: serde_json::Value = serde_json::from_str(&data)?;
    layout
        .as_object_mut()
        .ok_or("invalid table layout")?
        .insert("sort".into(), json!([[0, false]]));
    tx.execute(
        "UPDATE research_views SET layout=? WHERE kind='table'",
        [layout.to_string()],
    )?;
    attach(
        &tx,
        &case.folder.join("scan.pdf"),
        "main",
        "scan.pdf",
        &scan(),
    )?;
    tx.commit()?;
    Ok(())
}

fn read(db: &Connection, sql: &str) -> Result<Vec<Vec<Value>>> {
    let mut statement = db.prepare(sql)?;
    let width = statement.column_count();
    let rows = statement.query_map([], |row| {
        (0..width)
            .map(|i| row.get(i))
            .collect::<rusqlite::Result<_>>()
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[derive(PartialEq)]
struct Snapshot {
    events: Vec<[String; 4]>,
    review: Vec<Vec<Value>>,
    ids: Vec<Vec<Value>>,
    works: Vec<Vec<Value>>,
    trash: Vec<Vec<Value>>,
}

fn snapshot(db: &Connection) -> Result<Snapshot> {
    Ok(Snapshot {
        events: decisions(db)?,
        review: read(db, "SELECT * FROM review_decisions ORDER BY id")?,
        ids: read(
            db,
            "SELECT work_id,token FROM citation_ids ORDER BY work_id",
        )?,
        works: read(db, "SELECT id,title FROM works ORDER BY id")?,
        trash: read(db, "SELECT * FROM trash")?,
    })
}

fn table<'a, const N: usize>(text: &'a str, header: &str) -> Result<Vec<[&'a str; N]>> {
    let mut lines = text.lines();
    check(lines.next() == Some(header), "Wrong analysis table")?;
    lines
        .map(|line| {
            line.split('\t')
                .collect::<Vec<_>>()
                .try_into()
                .map_err(|_| "Wrong number of columns".into())
        })
        .collect()
}

fn export<const N: usize>(
    d: &Desktop,
    x: i32,
    header: &str,
    validate: impl FnOnce(&[[&str; N]]) -> Result,
) -> Result {
    d.copy("pending")?;
    d.click(x, 127)?;
    let mut copy = String::new();
    // Only the read-only copy action can be repeated while a new analysis is pending.
    d.wait(&format!("copy {header}"), || {
        d.click(260, 159)?;
        copy = d.clipboard()?;
        Ok(copy.lines().next() == Some(header))
    })?;
    validate(&table(&copy, header)?)
}

fn network(rows: &[[&str; 4]]) -> Result {
    let mut citations = rows.iter().filter(|row| row[0] == "Citation");
    check(
        citations
            .next()
            .is_some_and(|row| row[1..3] == ["alpine", "boreal"] && row[3].contains("10.1234/b"))
            && citations.next().is_none()
            && rows
                .iter()
                .any(|row| row[0] == "SharedAuthor" && row[3].contains("Wood")),
        "Citation direction or byline evidence lost",
    )
}

fn map(rows: &[[&str; 5]]) -> Result {
    let mut titles = Vec::new();
    let mut coords = Vec::new();
    for row in rows {
        titles.push(row[0]);
        let point = [row[1].parse::<f64>()?, row[2].parse::<f64>()?];
        check(
            point.iter().all(|v| v.is_finite()),
            "Non-finite report coordinates",
        )?;
        if !coords.contains(&point) {
            coords.push(point);
        }
    }
    titles.sort_unstable();
    check(
        titles == ["Boreal!", "alpine", "boreal"] && coords.len() >= 2,
        "Invalid report map",
    )
}

fn duplicates(rows: &[[&str; 5]]) -> Result {
    let [[left, right, source, id1, id2]] = rows else {
        return Err("Expected one duplicate pair".into());
    };
    check(
        matches!(
            (*left, *right),
            ("Boreal!", "boreal") | ("boreal", "Boreal!")
        ) && !source.is_empty()
            && !id1.is_empty()
            && !id2.is_empty()
            && id1 != id2,
        "Duplicates need evidence and independent report IDs",
    )
}

fn priority(rows: &[[&str; 2]]) -> Result {
    let [["Boreal!", score]] = rows else {
        return Err("Only the unreviewed report needs priority".into());
    };
    check(
        score.parse::<f64>()?.is_finite(),
        "Non-finite report priority",
    )
}

fn explore(d: &Desktop) -> Result {
    visible(d, "project reports", 227, 228)?;
    d.click(90, 712)?;
    d.wait("gallery PDF thumbnail", || {
        let rgb = d.pixels(850, 240, 144, 132)?;
        Ok(rgb
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|p| (76..105).contains(&p[0]))
            .count()
            > 5000)
    })?;
    export(d, 347, "Relation\tFrom\tTo\tSource", network)?;
    export(d, 442, "Title\tPC1\tPC2\tGroup\tRegion", map)?;
    export(
        d,
        610,
        "Left\tRight\tEvidence\tLeft ID\tRight ID",
        duplicates,
    )?;
    export(d, 697, "Title\tPriority", priority)
}

/// Check read-only exploration and save exactly one manually approved theme.
pub fn analysis(d: &Desktop) -> Result {
    let case = Study::copy(d, "research-analysis")?;
    prepare(&case)?;
    case.run(d, |d, db| {
        let before = snapshot(db)?;
        let cells = values(db)?;
        let library = project(d, false)?;
        explore(d)?;
        check(
            snapshot(db)? == before && values(db)? == cells,
            "Exploration altered research data",
        )?;
        d.click(530, 127)?;
        d.ink("suggestions", 386, 249, 42, 12)?;
        d.click(316, 255)?;
        d.ink("name selected group", 251, 279, 48, 14)?;
        d.click(262, 288)?;
        d.ink("theme form", 442, 156, 63, 14)?;
        paste(d, "Habitat")?;
        d.ink("theme label", 230, 120, 48, 14)?;
        check(
            snapshot(db)? == before && values(db)? == cells,
            "Theme applied before confirmation",
        )?;
        d.click(252, 261)?;
        d.wait("theme assignment", || {
            Ok(values(db)?.len() == cells.len() + 1)
        })?;
        let saved = values(db)?;
        let added: Vec<_> = saved.iter().filter(|row| !cells.contains(row)).collect();
        check(
            added.len() == 1
                && added[0][3..] == ["text", "value", "Habitat"]
                && cells.iter().all(|row| saved.contains(row))
                && snapshot(db)? == before,
            "Expected one confirmed theme with no other changes",
        )?;
        d.ink("themes after save", 386, 249, 42, 12)?;
        d.key(&["Escape"])?;
        visible(d, "original table", 230, 228)?;
        leave(d, &library)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_incomplete_exports_and_wrong_edges() {
        assert!(table::<2>("A\tB\nx", "A\tB").is_err());
        assert!(table::<2>("A\tB\nx\ty", "B\tA").is_err());
        let citation = ["Citation", "alpine", "boreal", "10.1234/b"];
        let byline = ["SharedAuthor", "alpine", "boreal", "Wood"];
        assert!(network(&[citation, byline]).is_ok());
        assert!(network(&[citation, citation, byline]).is_err());
        assert!(network(&[byline]).is_err());
        let mut reversed = citation;
        reversed.swap(1, 2);
        assert!(network(&[reversed, byline]).is_err());
    }

    #[test]
    fn rejects_collapsed_coordinates_and_merged_ids() {
        let mut points = [
            ["alpine", "0", "0", "g", "r"],
            ["Boreal!", "0", "0", "g", "r"],
            ["boreal", "1", "0", "g", "r"],
        ];
        assert!(map(&points).is_ok());
        for invalid in ["0", "NaN", "inf", ""] {
            points[2][1] = invalid;
            assert!(map(&points).is_err());
        }
        let mut pair = ["boreal", "Boreal!", "title", "a", "b"];
        assert!(duplicates(&[pair]).is_ok());
        pair[4] = "a";
        assert!(duplicates(&[pair]).is_err());
        pair[4] = "b";
        pair[2] = "";
        assert!(duplicates(&[pair]).is_err());
        assert!(priority(&[["Boreal!", "0.4"]]).is_ok());
        assert!(priority(&[["Boreal!", "NaN"]]).is_err());
        assert!(priority(&[["boreal", "0.4"]]).is_err());
    }
}
