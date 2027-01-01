//! Compare first and repeated citation renders on one temporary library.
#[cfg(not(feature = "library"))]
fn main() {
    eprintln!("Run this example with --features library");
}

#[cfg(feature = "library")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    benchmark::run()
}

#[cfg(feature = "library")]
mod benchmark {
    use std::{
        env, fs,
        hash::{DefaultHasher, Hash, Hasher},
        path::Path,
        process::Command,
        time::{Duration, Instant},
    };

    use reference_application::IndexMaintenance;
    use reference_citation::{BUILTINS, Cite, engine::render};
    use reference_domain::ReferenceId;
    use reference_storage::SqliteStore;

    type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
    const SIZE: i64 = 100_000;
    const DB: &str = "synthetic-citations.sqlite3";
    const SIZES: [usize; 4] = [1, 10, 100, 1_000];
    const STYLES: [&str; 2] = ["NLM", "APA"];

    fn seed(path: &Path, count: i64) -> Result<()> {
        let mut db = SqliteStore::open(path)?;
        // The development shell provides the SQLite CLI. Seed a fresh file
        // in one transaction; index construction is outside the measurements.
        let sql = format!(
            "
            PRAGMA foreign_keys=ON;
            BEGIN;
            WITH RECURSIVE seq(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM seq WHERE n<{count})
            INSERT INTO works(id,citation_key,kind,title,year,container_title,doi)
            SELECT n,'test'||n,'article-journal','Fictional lunar catalogue '||n,
                   1990+n%35,'Journal of Imaginary Skies','10.0000/fiction.'||n FROM seq;
            INSERT INTO authors(work_id,position,family,given_name)
            SELECT id,0,'Scribe'||id,'Iris' FROM works;
            INSERT INTO authors(work_id,position,organization)
            SELECT id,1,'Imaginary Archive' FROM works;
            INSERT INTO work_metadata(work_id,position,name,value)
            SELECT id,0,'journal-abbreviation','J Imag Sky' FROM works UNION ALL
            SELECT id,1,'volume','8' FROM works UNION ALL
            SELECT id,2,'pages','142-149' FROM works;
            COMMIT;"
        );
        if !Command::new("sqlite3")
            .arg("-batch")
            .arg("-bail")
            .arg(path)
            .arg(sql)
            .status()?
            .success()
        {
            return Err("Could not generate the synthetic records".into());
        }
        db.rebuild_search_index()?;
        Ok(())
    }

    fn selection(count: usize) -> Vec<ReferenceId> {
        // Same coprime stride and seed as the reference-cli benchmark.
        (0..count)
            .map(|i| ReferenceId((i as i64 * 48_271 + 17) % SIZE + 1))
            .collect()
    }

    struct Measurement {
        read: Duration,
        render: Duration,
        signature: u64,
        warnings: usize,
    }

    fn measure(path: &Path, style: &str, ids: &[ReferenceId]) -> Result<Measurement> {
        let cluster = ids.iter().map(|&id| Cite { id, page: None }).collect();
        let start = Instant::now();
        let works = SqliteStore::read_selection(path, ids)?;
        let read = start.elapsed();
        let start = Instant::now();
        let output = render(style, "", &works, &[cluster])?;
        let render = start.elapsed();
        if !works.iter().map(|r| r.id).eq(ids.iter().copied())
            || output.citations.len() != 1
            || output.bibliography.len() != ids.len()
        {
            return Err("Incomplete selection or output".into());
        }
        // Retain a checksum only. Drop all strings before the next reading.
        let mut digest = DefaultHasher::new();
        output.hanging_indent.hash(&mut digest);
        for row in output.citations.iter().chain(&output.bibliography) {
            row.len().hash(&mut digest);
            for run in row {
                (
                    &run.text,
                    run.bold,
                    run.italic,
                    run.subscript,
                    run.superscript,
                    &run.url,
                )
                    .hash(&mut digest);
            }
        }
        Ok(Measurement {
            read,
            render,
            signature: digest.finish(),
            warnings: output.warnings.len(),
        })
    }

    fn memory(label: &str) -> String {
        fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|s| {
                s.lines()
                    .find(|l| l.starts_with(label))?
                    .split_whitespace()
                    .nth(1)
                    .map(str::to_owned)
            })
            .unwrap_or_else(|| "n/a".into())
    }

    fn pair(index: usize, n: usize) -> Result<()> {
        let ids = selection(n);
        let mut last = None;
        let baseline = memory("VmRSS:");
        for pass in ["first", "repeat"] {
            let m = measure(Path::new(DB), BUILTINS[index], &ids)?;
            if last.replace(m.signature).is_some_and(|v| v != m.signature) {
                return Err("Repeated render differs".into());
            }
            println!(
                "{} {n} {pass} {:.3} {:.3} {:.3} {baseline} {} {} {}",
                STYLES[index],
                m.read.as_secs_f64() * 1e3,
                m.render.as_secs_f64() * 1e3,
                (m.read + m.render).as_secs_f64() * 1e3,
                memory("VmRSS:"),
                memory("VmHWM:"),
                m.warnings
            );
        }
        Ok(())
    }

    pub(super) fn run() -> Result<()> {
        // Each size/style pair gets a fresh process, isolating its peak from
        // both database seeding and previously measured selection sizes.
        let args: Vec<_> = env::args().skip(1).collect();
        if let [style, size] = args.as_slice() {
            let n = size.parse()?;
            if let Some(index) = STYLES.iter().position(|name| *name == style)
                && SIZES.contains(&n)
            {
                return pair(index, n);
            }
        }
        if !args.is_empty() {
            return Err("Run without arguments".into());
        }
        let temp = tempfile::tempdir()?;
        let path = temp.path().join(DB);
        seed(&path, SIZE)?;
        println!("records={SIZE} bytes={}", fs::metadata(&path)?.len());
        println!("style n pass read_ms render_ms total_ms start_kib after_kib peak_kib warnings");
        let exe = env::current_exe()?;
        for style in STYLES {
            for size in SIZES {
                if !Command::new(&exe)
                    .current_dir(temp.path())
                    .arg(style)
                    .arg(size.to_string())
                    .status()?
                    .success()
                {
                    return Err("Citation benchmark worker failed".into());
                }
            }
        }
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::collections::HashSet;
        #[test]
        fn samples_are_distinct_nested_and_cover_the_library() {
            let ids = selection(1000);
            assert_eq!(ids.len(), 1000);
            assert_eq!(ids.iter().collect::<HashSet<_>>().len(), 1000);
            assert!(ids.iter().all(|id| (1..=100_000).contains(&id.0)));
            assert!(ids.iter().any(|id| id.0 > 99_000));
            assert_eq!(selection(10), ids[..10]);
        }

        #[test]
        fn readings_contain_complete_results_and_do_not_retain_previous_output() -> Result<()> {
            let tmp = tempfile::tempdir()?;
            let path = tmp.path().join("library.sqlite3");
            seed(&path, 12)?;
            let selected = [ReferenceId(8), ReferenceId(3)];
            for style in &BUILTINS[..2] {
                let one = measure(&path, style, &selected)?;
                let two = measure(&path, style, &selected)?;
                assert_eq!(one.signature, two.signature);
                assert!(one.warnings == 0);
                assert!(measure(&path, style, &[ReferenceId(13)]).is_err());
            }
            Ok(())
        }
    }
}
