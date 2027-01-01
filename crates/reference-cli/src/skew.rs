//! Stress one shared title/year across distinct records. Never enumerate the
//! quadratic set of possible pairs. The first sample follows a fresh SQLite
//! connection for each case, with the operating system's file cache intact.

use std::collections::BTreeSet;
use std::path::Path;
use std::time::{Duration, Instant};

use reference_application::{
    Library, ListScope, SearchFilter, SearchSort, SortColumn, SortDirection,
};
use reference_domain::ReferenceId;
use reference_storage::SqliteStore;

use crate::metrics::{PAGE, Result, ms, p95, request, verify};

pub(super) fn measure(path: &Path, count: u32, repeats: u32) -> Result {
    println!("case,first_ms,warm_p50_ms,warm_p95_ms");
    let expected: Vec<_> = (1..=count).map(|n| ReferenceId(n.into())).collect();
    let normal = SearchFilter::TitleContains("repeated");
    let regex = SearchFilter::Advanced("title:/^Repeated Study$/");
    let sort = SearchSort::Column(SortColumn::Title, SortDirection::Ascending);
    for (name, filter, order) in [
        ("title", normal, SearchSort::Registration),
        ("regex", regex, SearchSort::Registration),
        ("sort_title", SearchFilter::TitleContains(""), sort),
    ] {
        let mut query = request(filter, 0, 0);
        query.sort = order;
        let mut library = Library::new(SqliteStore::open(path)?);
        let mut pages = Vec::new();
        for i in 0..=repeats {
            query.generation = u64::from(i);
            let start = Instant::now();
            let page = library.browse(query, None)?;
            pages.push(start.elapsed());
            verify(
                &page,
                count,
                &expected[..PAGE.min(count) as usize],
                query.generation,
            )?;
        }
        report(&format!("page_{name}"), count as usize, pages);
        drop(library);

        let mut library = Library::new(SqliteStore::open(path)?);
        let mut indices = Vec::new();
        for i in 0..=repeats {
            query.generation = u64::from(i);
            let start = Instant::now();
            let index = library.list_index(query, ListScope::Active(None))?;
            indices.push(start.elapsed());
            if index.ids != expected {
                return Err(format!("unexpected IDs for {name}").into());
            }
        }
        report(&format!("all_ids_{name}"), count as usize, indices);
    }
    memory("before_duplicates");
    duplicates(path, repeats)?;
    memory("after_duplicates");
    Ok(())
}

fn duplicates(path: &Path, repeats: u32) -> Result {
    let mut store = SqliteStore::open(path)?;
    let mut first = Vec::new();
    let mut next = Vec::new();
    let mut cancel = Vec::new();
    for i in 0..=repeats {
        let mut excluded = BTreeSet::new();
        let start = Instant::now();
        let mut scan = store.duplicate_scan()?;
        let a = scan
            .next_pair(&mut store, &excluded)?
            .ok_or("no first pair")?;
        first.push(start.elapsed());
        if a.works().each_ref().map(|w| w.id.0) != [1, 2] || !a.evidence().title_year {
            return Err("wrong first pair".into());
        }
        if i == 0 {
            memory("first_pair");
        }
        let start = Instant::now();
        excluded.insert(a.signature());
        let b = scan
            .next_pair(&mut store, &excluded)?
            .ok_or("no second pair")?;
        next.push(start.elapsed());
        if b.works().each_ref().map(|w| w.id.0) != [1, 3] || !b.evidence().title_year {
            return Err("wrong next pair".into());
        }
        let start = Instant::now();
        drop(scan);
        cancel.push(start.elapsed());
        // A fresh cursor must skip the dismissed item too. Check this once
        // outside the timings for advancing the active review.
        if i == 0 && store.duplicate_scan()?.next_pair(&mut store, &excluded)? != Some(b) {
            return Err("dismissal lost on rescan".into());
        }
    }
    report("scan_and_first_pair", 1, first);
    report("dismiss_and_next_pair", 1, next);
    report("drop_scan", 1, cancel);
    Ok(())
}

fn report(case: &str, count: usize, mut samples: Vec<Duration>) {
    let first = crate::metrics::series(case, count, &mut samples);
    let tail = p95(&mut samples);
    let median = samples[(samples.len() - 1) / 2];
    println!("{case},{:.6},{:.6},{:.6}", ms(first), ms(median), ms(tail));
}

// RSS and high-water mark cover the whole CLI process, including seeding.
// Reading procfs is optional on systems without Linux process statistics.
fn memory(phase: &str) {
    if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
        for name in ["VmRSS", "VmHWM"] {
            if let Some(value) = status
                .lines()
                .find_map(|line| line.strip_prefix(&format!("{name}:")))
            {
                println!("{phase}_{name}={}", value.trim());
            }
        }
    }
}
