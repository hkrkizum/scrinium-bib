//! Time search through the first matching painted row on a private software display.
use super::framebuffer::Frame;
use crate::{
    driver::Desktop,
    environment::Result,
    fixtures::{citation_id, read_db},
};
use rusqlite::{Connection, OpenFlags};
use serde_json::json;
use std::{
    collections::BTreeMap,
    path::Path,
    thread,
    time::{Duration, Instant},
};

/// Seed a library initialized by the measured binary. Existing records invalidate the fixture.
pub(crate) fn seed(path: &Path, count: usize) -> Result {
    let mut db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    let tx = db.transaction()?;
    if count == 0 || tx.prepare("SELECT 1 FROM works LIMIT 1")?.exists([])? {
        return Err("Expected a positive row count and empty library".into());
    }
    tx.execute(
        "WITH RECURSIVE ids(i) AS (
            VALUES (1) UNION ALL SELECT i+1 FROM ids WHERE i < ?
         )
         INSERT INTO works(citation_key,kind,title,year,container_title)
         SELECT printf('sample%06d',i), 'report',
              CASE WHEN i=2 THEN 'Elm' WHEN i=10 THEN 'Waterfall Spring'
                   WHEN i%10=0 THEN 'Water'
                   ELSE printf('Ordinary title %06d',i) END,
              1990+i%35, printf('Journal %04d',i%1500) FROM ids ORDER BY i",
        [i64::try_from(count)?],
    )?;
    let added = tx.execute(
        "INSERT INTO authors(work_id,position,family,given_name)
               SELECT id,0,printf('Family %05d',id%10000),'Alex' FROM works",
        [],
    )?;
    if added != count {
        return Err("Wrong synthetic library size".into());
    }
    tx.commit()?;
    Ok(())
}

fn title(rgb: &[u8]) -> Option<&'static str> {
    // The blue channel of the first 132 pixels excludes the year and selection indicator.
    let mut dark = false;
    for (index, pixel) in rgb.as_chunks::<3>().0.iter().enumerate() {
        if pixel[2] < 125 {
            dark = true;
            if (85..110).contains(&(index % 132)) {
                return Some("Waterfall");
            }
        }
    }
    dark.then_some("Elm")
}

fn verify_idle(current: Option<&str>, target: &str) -> Result {
    if current == Some(target) {
        return Err("Stale results would satisfy the next search".into());
    }
    Ok(())
}

fn stats(samples: &[f64]) -> Result<(f64, f64)> {
    let mut sorted = samples.to_vec();
    let n = sorted.len();
    if n == 0 {
        return Err("Missing search samples".into());
    }
    sorted.sort_by(f64::total_cmp);
    Ok((
        (sorted[(n - 1) / 2] + sorted[n / 2]) / 2.0,
        sorted[(n * 95 - 1) / 100],
    ))
}

struct Search<'a> {
    d: &'a Desktop,
    frame: Frame,
    keys: [String; 3],
}

impl Search<'_> {
    fn current(&self) -> Result<Option<&'static str>> {
        Ok(title(&self.frame.pixels(499, 255, 132, 19)?))
    }

    fn verify(&self, key: &str) -> Result {
        self.d.click(540, 265)?;
        self.d.key(&["ctrl+c"])?;
        self.d.copied("citation of first visible result", key)
    }

    fn query(&self, label: &str, text: &str, calibrate: bool) -> Result<f64> {
        let d = self.d;
        d.key(&["ctrl+f", "ctrl+a"])?;
        if !calibrate {
            verify_idle(self.current()?, label)?;
        }
        let start = Instant::now();
        d.xdo(&["type", "--delay", "1", text])?;
        d.xdo(&["key", "--delay", "1", "Return"])?;
        if calibrate {
            d.wait_for(label, Duration::from_secs(240), || {
                Ok(self.current()? == Some(label))
            })?;
        } else {
            while self.current()? != Some(label) {
                d.alive()?;
                if start.elapsed() > Duration::from_secs(15) {
                    return Err(format!("No matching frame for {label}").into());
                }
                thread::sleep(Duration::from_millis(2));
            }
        }
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        Ok(if calibrate {
            ms
        } else {
            (ms * 10.0).round_ties_even() / 10.0
        })
    }

    fn scroll(&self) -> Result<f64> {
        let d = self.d;
        d.xdo(&["mousemove", "--window", &d.window()?, "690", "405"])?;
        d.wait("first Waterfall title", || {
            Ok(self.current()? == Some("Waterfall"))
        })?;
        let start = Instant::now();
        d.xdo(&["click", "--repeat", "6", "--delay", "10", "5"])?;
        d.wait("scrolled down", || Ok(self.current()? == Some("Elm")))?;
        d.xdo(&["click", "--repeat", "12", "--delay", "10", "4"])?;
        d.wait("returned to first row", || {
            Ok(self.current()? == Some("Waterfall"))
        })?;
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        d.copy("pending")?;
        self.verify(&self.keys[2])?;
        Ok(ms)
    }

    fn series(&self, calibrate: bool, scroll: bool) -> Result<BTreeMap<&'static str, f64>> {
        let mut result = BTreeMap::new();
        for (label, text, key) in [
            ("Elm", "elm", &self.keys[1]),
            ("Waterfall", "water", &self.keys[2]),
        ] {
            result.insert(label, self.query(label, text, calibrate)?);
            self.verify(key)?;
        }
        if scroll {
            result.insert("scroll", self.scroll()?);
        }
        Ok(result)
    }
}

struct Options {
    rows: usize,
    groups: usize,
    samples: usize,
}

fn measure(d: &Desktop, options: Options) -> Result {
    d.start(None, |_| Ok(()))?;
    seed(&d.db, options.rows)?;
    let keys = {
        let db = read_db(&d.db)?;
        let key = |id: i64| -> Result<String> {
            let token: Vec<u8> = db.query_row(
                "SELECT token FROM citation_ids WHERE work_id=?",
                [id],
                |row| row.get(0),
            )?;
            citation_id(&token)
        };
        [key(1)?, key(2)?, key(10)?]
    };
    let start = Instant::now();
    d.start(Some(&d.db),|d|{
        let search=Search{d,frame:Frame::attach(d)?,keys};
        d.wait_for("initial results",Duration::from_secs(240),||Ok(search.current()?.is_some()))?;
        let startup=start.elapsed().as_secs_f64()*1000.0;
        d.copy("pending")?;
        search.verify(&search.keys[0])?;
        let scroll=options.rows>=500;
        let first=search.series(true,scroll)?;
        for group in 1..=options.groups {
            let mut results=BTreeMap::<_,Vec<_>>::new();
            for _ in 0..options.samples {
                for (name,time) in search.series(false,scroll)? {
                    results.entry(name).or_default().push(time);
                }
            }
            let mut median=BTreeMap::new();
            let mut p95=BTreeMap::new();
            for (name,samples) in &results {
                let (mid,high)=stats(samples)?;
                median.insert(name,mid);
                p95.insert(name,high);
            }
            let report=json!({"rows":options.rows,"startup_ms":startup,"group":group,"first_ms":first,
                              "samples_ms":results,"median_ms":median,"p95_ms":p95});
            println!("{report}");
        }
        Ok(())
    })
}

/// Run the Q02 workload using its original command-line and JSON fields.
pub fn run(args: &[String]) -> Result {
    let (binary, options) = args
        .split_first()
        .ok_or("library-screen BINARY [--rows N] [--samples N] [--groups N]")?;
    let mut plan = Options {
        rows: 100000,
        groups: 3,
        samples: 30,
    };
    let mut flags = options.iter();
    while let Some(name) = flags.next() {
        let value = flags
            .next()
            .ok_or("missing search measurement value")?
            .parse()?;
        match name.as_str() {
            "--rows" => plan.rows = value,
            "--groups" => plan.groups = value,
            "--samples" => plan.samples = value,
            _ => return Err(format!("Unknown library-screen option {name}").into()),
        }
    }
    if plan.rows < 10 || plan.samples == 0 || plan.groups == 0 {
        return Err("Expected at least 10 rows and positive sample counts".into());
    }
    let reports = tempfile::tempdir()?;
    let d = Desktop::measured(Path::new(binary), reports.path(), Duration::from_secs(240))?;
    d.scenario("Q02");
    measure(&d, plan).and(d.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verify_stale_results_and_nearest_rank() -> Result {
        let mut pixels = vec![255; 132 * 19 * 3];
        assert_eq!(title(&pixels), None);
        pixels[3 * 7 + 2] = 30;
        assert_eq!(title(&pixels), Some("Elm"));
        assert!(verify_idle(title(&pixels), "Elm").is_err());
        pixels[3 * (132 + 90) + 2] = 30;
        assert_eq!(title(&pixels), Some("Waterfall"));
        verify_idle(title(&pixels), "Elm")?;
        let samples: Vec<_> = (1..=20).rev().map(f64::from).collect();
        assert_eq!(stats(&samples)?, (10.5, 19.0));
        assert_eq!(stats(&[1.0])?, (1.0, 1.0));
        assert!(stats(&[]).is_err());
        Ok(())
    }

    #[test]
    fn reject_existing_library_and_keep_distinct_search_titles() -> Result {
        let file = tempfile::NamedTempFile::new()?;
        let db = Connection::open(file.path())?;
        db.execute_batch("CREATE TABLE works(id INTEGER PRIMARY KEY,citation_key,kind,title,year,container_title);
            CREATE TABLE authors(work_id,position,family,given_name)")?;
        seed(file.path(), 500)?;
        assert!(seed(file.path(), 1).is_err());
        let count = |pattern: &str| {
            db.query_row(
                "SELECT count(*) FROM works WHERE title LIKE ?",
                [pattern],
                |row| row.get::<_, i64>(0),
            )
        };
        assert_eq!(count("Water%")?, 50);
        assert_eq!(count("Waterfall Spring")?, 1);
        assert_eq!(count("Elm")?, 1);
        assert_eq!(count("Ordinary%")?, 449);
        Ok(())
    }
}
