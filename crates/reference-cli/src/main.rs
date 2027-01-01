//! Reproducible, offline measurements on a new synthetic library.

mod fixture;
mod metrics;
mod skew;
#[cfg(test)]
mod tests;
mod viewport;

use std::ffi::OsString;
use std::fs::File;
use std::path::Path;
use std::time::Instant;

use reference_application::{Library, SearchFilter, SearchRequest};
use reference_domain::{LabelId, ReferenceId};
use reference_storage::SqliteStore;

use crate::fixture::seed;
use crate::metrics::{PAGE, Profile, Result, SEED, ms, p95, request, slot, verify};

fn main() -> Result {
    let mut args: Vec<_> = std::env::args_os().skip(1).collect();
    let count = fixture_size(&mut args)?;
    let (output, profile) = options(&args)?;
    run(output, count, 30, profile)
}

fn fixture_size(args: &mut Vec<OsString>) -> Result<u32> {
    let Some(i) = args.iter().position(|arg| arg == "--rows") else {
        return Ok(100_000);
    };
    if i == 0 || args[i - 1] == "--keep" {
        return Err("unexpected --rows".into());
    }
    let value = match args.get(i + 1).and_then(|arg| arg.to_str()) {
        Some("1000") => 1_000,
        Some("10000") => 10_000,
        Some("100000") => 100_000,
        _ => return Err("--rows must be 1000, 10000 or 100000".into()),
    };
    args.drain(i..=i + 1);
    Ok(value)
}

fn options(args: &[OsString]) -> Result<(Option<&Path>, Profile)> {
    const USAGE: &str =
        "usage: reference-cli benchmark [--rows N] [--rich | --skew] [--keep NEW_DIRECTORY]";
    let mut args = args.iter();
    if args.next().is_none_or(|arg| arg != "benchmark") {
        return Err(USAGE.into());
    }
    let mut output = None;
    let mut profile = Profile::Standard;
    while let Some(arg) = args.next() {
        if arg == "--rich" && profile == Profile::Standard {
            profile = Profile::Rich;
        } else if arg == "--skew" && profile == Profile::Standard {
            profile = Profile::Skew;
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
    Ok((output, profile))
}

fn run(output: Option<&Path>, count: u32, repeats: u32, profile: Profile) -> Result {
    if let Some(dir) = output {
        std::fs::create_dir(dir)?;
    }
    // SQLite only opens our own temporary file, never a caller-supplied path.
    let temporary = tempfile::tempdir()?;
    let path = std::path::absolute(temporary.path())?.join("library.sqlite3");
    let name = match profile {
        Profile::Standard => "standard",
        Profile::Rich => "rich",
        Profile::Skew => "skew",
    };
    println!("works={count} seed={SEED} samples={repeats} page={PAGE} profile={name}");
    let start = Instant::now();
    let tag = seed(&path, count, profile)?;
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
    if profile == Profile::Skew {
        skew::measure(&path, count, repeats)?;
    } else {
        let rich = profile == Profile::Rich;
        let mut library = measure_reopen(&path, count)?;
        measure(&mut library, count, repeats, tag, rich)?;
        exercise_edits(&mut library, &path, count, repeats)?;
        viewport::measure(&mut library, count, repeats, rich)?;
    }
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
        for _ in 0..=repeats {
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
        metrics::series(&format!("page_{name}"), total as usize, &mut pages);
        metrics::series(&format!("count_{name}"), total as usize, &mut counts);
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
    for i in 0..=repeats {
        let mut changed = selected.bibliography.clone();
        changed.title = format!("Edited {i} {key}");
        let start = Instant::now();
        reference_services::catalog::revise(
            library,
            &selected,
            &changed,
            selected.citation_key.label(),
        )?;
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
    metrics::series("edit_and_search", 1, &mut times);
    println!("edit_and_search_p95_ms={:.3}", ms(p95(&mut times)));
    // Measure writer and reader separately to catch work shifted to the writer.
    let mut writer = Library::new(SqliteStore::open(path)?);
    let start = Instant::now();
    reference_services::catalog::revise(
        &mut writer,
        &selected,
        &original.bibliography,
        selected.citation_key.label(),
    )?;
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
