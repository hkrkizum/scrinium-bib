//! Reproducible, offline measurements on a new synthetic library.

mod fixture;
#[cfg(test)]
mod tests;
mod viewport;

use std::ffi::OsString;
use std::fs::File;
use std::path::Path;
use std::time::{Duration, Instant};

use reference_application::{BrowsePage, Library, SearchFilter, SearchRequest, SearchSort};
use reference_domain::{LabelId, ReferenceId};
use reference_storage::SqliteStore;

use crate::fixture::{SEED, seed, slot};

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;
const PAGE: u32 = 50;

fn main() -> Result {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let (output, rich) = options(&args)?;
    run(output, 100_000, 30, rich)
}

fn options(args: &[OsString]) -> Result<(Option<&Path>, bool)> {
    const USAGE: &str = "usage: reference-cli benchmark [--rich] [--keep NEW_DIRECTORY]";
    let mut args = args.iter();
    if args.next().is_none_or(|arg| arg != "benchmark") {
        return Err(USAGE.into());
    }
    let mut output = None;
    let mut rich = false;
    while let Some(arg) = args.next() {
        if arg == "--rich" && !rich {
            rich = true;
        } else if arg == "--keep" && output.is_none() {
            let dir = args
                .next()
                .filter(|dir| !dir.as_encoded_bytes().starts_with(b"--"))
                .ok_or(USAGE)?;
            output = Some(Path::new(dir));
        } else {
            return Err(USAGE.into());
        }
    }
    Ok((output, rich))
}

fn run(output: Option<&Path>, count: u32, repeats: u32, rich: bool) -> Result {
    if let Some(dir) = output {
        std::fs::create_dir(dir)?;
    }
    // SQLite only opens our own temporary file, never a caller-supplied path.
    let temporary = tempfile::tempdir()?;
    let path = std::path::absolute(temporary.path())?.join("library.sqlite3");
    let profile = if rich { "rich" } else { "standard" };
    println!("works={count} seed={SEED} samples={repeats} page={PAGE} profile={profile}");
    let start = Instant::now();
    let tag = seed(&path, count, rich)?;
    println!(
        "seed_ms={:.3} bytes={}",
        ms(start.elapsed()),
        path.metadata()?.len()
    );
    let mut library = Library::new(SqliteStore::open(&path)?);
    let start = Instant::now();
    library.rebuild_search_index()?;
    println!(
        "build_index_ms={:.3} indexed_bytes={}",
        ms(start.elapsed()),
        path.metadata()?.len()
    );
    drop(library);
    let mut library = measure_reopen(&path, count)?;
    measure_writer_search(&path, count, repeats)?;
    measure(&mut library, count, repeats, tag, rich)?;
    exercise_edits(&mut library, &path, count, repeats)?;
    viewport::measure(&mut library, count, repeats, rich)?;
    drop(library);
    if let Some(dir) = output {
        let mut saved = File::create_new(dir.join("library.sqlite3"))?;
        std::io::copy(&mut File::open(path)?, &mut saved)?;
        saved.sync_all()?;
    }
    Ok(())
}

// The unfiltered first page bypasses FTS. Time a real indexed query on a
// separate connection, including open time in the end-to-end figure.
fn measure_reopen(path: &Path, count: u32) -> Result<Library<SqliteStore>> {
    let query = request(SearchFilter::TitleContains("phq-9"), 0, 1);
    let start = Instant::now();
    let mut library = Library::new(SqliteStore::open(path)?);
    let opened = start.elapsed();
    let page = library.browse(query, None)?;
    let elapsed = start.elapsed();
    let total = count / 10;
    let ids: Vec<_> = (0..total.min(PAGE))
        .map(|i| ReferenceId(i64::from(3 + i * 10)))
        .collect();
    verify(&page, total, &ids, query.generation)?;
    println!(
        "open_ms={:.3} first_search_ms={:.3} reopen_and_search_ms={:.3}",
        ms(opened),
        ms(elapsed - opened),
        ms(elapsed)
    );
    Ok(library)
}

fn request(filter: SearchFilter<'_>, offset: u32, generation: u64) -> SearchRequest<'_> {
    SearchRequest {
        filter,
        sort: SearchSort::Registration,
        offset,
        limit: PAGE,
        generation,
    }
}

fn verify(page: &BrowsePage, total: u32, expected: &[ReferenceId], generation: u64) -> Result {
    if page.page.generation != generation
        || page.page.total != u64::from(total)
        || !page
            .page
            .records
            .iter()
            .map(|work| work.id)
            .eq(expected.iter().copied())
        || page.memberships.len() != expected.len() * 2
    {
        return Err("unexpected page, generation, membership count or total".into());
    }
    for &id in expected {
        let slot = slot(u32::try_from(id.0)?);
        for name in [
            format!("Topic {}", slot % 10),
            format!("Stage {}", slot / 10 % 2),
        ] {
            let label = page
                .labels
                .iter()
                .find(|label| label.name == name)
                .ok_or("missing label")?;
            if !page.memberships.contains(&(id, label.id)) {
                return Err("missing membership".into());
            }
        }
    }
    Ok(())
}

fn ms(value: Duration) -> f64 {
    value.as_secs_f64() * 1000.0
}

fn p95(samples: &mut [Duration]) -> Duration {
    samples.sort_unstable();
    samples[(samples.len() * 95).div_ceil(100) - 1]
}

fn measure(
    library: &mut Library<SqliteStore>,
    count: u32,
    repeats: u32,
    tag: LabelId,
    rich: bool,
) -> Result {
    let all = SearchFilter::TitleContains("");
    let title = SearchFilter::TitleContains;
    let mut state = SEED;
    let mut generation = 0;
    let sparse: Vec<_> = (1..=count)
        .filter(|&n| slot(n) < 100)
        .map(|n| ReferenceId(i64::from(n)))
        .collect();
    println!("case,total,page_p50_ms,page_p95_ms,count_probe_p95_ms");
    // With the fixed permutation, IDs ending in 3 have topic 0 and IDs ending in 4 have topic 1.
    let mut cases = vec![
        ("first", all, None, 1, 1),
        ("middle", all, None, 1, 1),
        ("last", all, None, 1, 1),
        ("random", all, None, 1, 1),
        ("short_1", title("\u{03ba}"), None, 4, 10),
        ("short_2", title("\u{3046}\u{3064}"), None, 3, 10),
        ("phq", title("phq-9"), None, 3, 10),
        ("sparse", title("study 000"), None, 1, 1),
        ("common", title("study"), None, 1, 1),
        (
            "tag_name",
            SearchFilter::TagContains("topic 0"),
            None,
            3,
            10,
        ),
        ("tag_scope", all, Some(tag), 3, 10),
    ];
    if rich {
        // Distinct record IDs in the long abstracts exercise the selective
        // search path without changing any of the baseline match sets.
        cases.push((
            "abstract_id",
            SearchFilter::AbstractContains("record 000003"),
            None,
            3,
            count,
        ));
    }
    for (name, filter, scope, first, step) in cases {
        let total = if name == "sparse" {
            sparse.len() as u32
        } else {
            count / step
        };
        let mut pages = Vec::new();
        let mut counts = Vec::new();
        for _ in 0..repeats {
            let offset = match name {
                "middle" => count / 2,
                "last" => count - PAGE,
                "random" => {
                    state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    state % (count / PAGE) * PAGE
                }
                _ => 0,
            };
            let expected: Vec<_> = (offset..total.min(offset + PAGE))
                .map(|i| {
                    if name == "sparse" {
                        sparse[i as usize]
                    } else {
                        ReferenceId(i64::from(first + i * step))
                    }
                })
                .collect();
            generation += 1;
            let query = request(filter, offset, generation);
            let start = Instant::now();
            let page = library.browse(query, scope)?;
            pages.push(start.elapsed());
            verify(&page, total, &expected, generation)?;

            // The public API returns rows and total together. A separate zero-limit
            // call estimates count latency, including label catalog and transaction.
            generation += 1;
            let probe = SearchRequest {
                limit: 0,
                generation,
                ..query
            };
            let start = Instant::now();
            let empty = library.browse(probe, scope)?;
            counts.push(start.elapsed());
            verify(&empty, total, &[], generation)?;
        }
        let tail = p95(&mut pages);
        println!(
            "{name},{total},{:.3},{:.3},{:.3}",
            ms(pages[(pages.len() - 1) / 2]),
            ms(tail),
            ms(p95(&mut counts))
        );
    }
    Ok(())
}

fn exercise_edits(
    library: &mut Library<SqliteStore>,
    path: &Path,
    count: u32,
    repeats: u32,
) -> Result {
    let id = ReferenceId(i64::from(count));
    let key = format!("ref{count:06}");
    let query = request(SearchFilter::CitationKey(&key), 0, 1);
    let mut page = library.browse(query, None)?;
    verify(&page, 1, &[id], query.generation)?;
    let original = page.page.records.remove(0);
    let mut selected = original.clone();
    let mut times = Vec::new();
    for i in 1..=repeats {
        let mut changed = selected.bibliography.clone();
        changed.title = format!("Edited {i} {key}");
        let start = Instant::now();
        library.edit(&selected, &changed)?;
        let term = format!("edited {i} ");
        let query = request(SearchFilter::TitleContains(&term), 0, u64::from(i));
        let mut page = library.browse(query, None)?;
        times.push(start.elapsed());
        verify(&page, 1, &[id], query.generation)?;
        selected = page.page.records.remove(0);
        if selected.bibliography != changed || selected.citation_key != original.citation_key {
            return Err("edited record changed identity or spelling".into());
        }
    }
    println!("edit_and_search_p95_ms={:.3}", ms(p95(&mut times)));
    // Measure writer and reader separately to catch work shifted to the writer.
    let mut writer = Library::new(SqliteStore::open(path)?);
    let start = Instant::now();
    writer.edit(&selected, &original.bibliography)?;
    let write = start.elapsed();
    let start = Instant::now();
    let restored = library.browse(
        request(
            SearchFilter::TitleContains(&original.bibliography.title),
            0,
            1,
        ),
        None,
    )?;
    println!(
        "external_write_ms={:.3} external_search_ms={:.3}",
        ms(write),
        ms(start.elapsed())
    );
    verify(&restored, 1, &[id], 1)?;
    if restored.page.records[0] != original {
        return Err("original was not restored".into());
    }
    let stale = library.browse(request(SearchFilter::TitleContains("edited"), 0, 2), None)?;
    verify(&stale, 0, &[], 2)?;
    Ok(())
}

fn measure_writer_search(path: &Path, count: u32, repeats: u32) -> Result {
    for (case, term, expected) in [
        ("all", "", count),
        ("key", "ref000003", 1),
        ("topic", "PHQ-9", count / 10),
        ("missing", "Cloud", 0),
    ] {
        let mut samples = Vec::new();
        let mut first = Duration::ZERO;
        for i in 0..=repeats {
            let start = Instant::now();
            let (total, rows) = SqliteStore::word_candidates(path, term)?;
            let elapsed = start.elapsed();
            if total != expected as usize || rows.len() != total.min(SqliteStore::WORD_LIMIT) {
                return Err("Wrong picker candidate count".into());
            }
            if i == 0 {
                first = elapsed;
            } else {
                samples.push(elapsed);
            }
        }
        let tail = p95(&mut samples);
        println!(
            "picker={case} total={expected} first_ms={:.3} p50_ms={:.3} p95_ms={:.3}",
            ms(first),
            ms(samples[(samples.len() - 1) / 2]),
            ms(tail)
        );
    }
    Ok(())
}
