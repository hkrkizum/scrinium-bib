//! Time the same compact storage calls as the virtual table, excluding GPUI
//! rendering, message delivery and all fixture verification.
use std::cmp::Reverse;
use std::ops::Range;
use std::time::{Duration, Instant};

use reference_application::{
    Library, ListIndex, ListPdf, ListRow, ListScope, SearchFilter, SearchSort, SortColumn,
    SortDirection,
};
use reference_domain::ReferenceId;
use reference_storage::SqliteStore;

use crate::fixture::bibliography;
use crate::metrics::{PAGE, Result, SEED, ms, p95, request, slot, verify};

const QUERY: &str = r#"year:2018..2023 AND (title:PHQ-9 OR tag:"Topic 1")"#;
const SPARSE: &str = r#"title:"study 000" OR abstract:"record 000003""#;

// Mirror the GPUI worker's 50-row block plus the two adjacent blocks.
pub(super) fn prefetch(position: usize, count: usize) -> Range<usize> {
    let size = PAGE as usize;
    let base = position / size * size;
    base.saturating_sub(size)..count.min(base + 2 * size)
}

fn report(case: &str, count: usize, mut times: Vec<Duration>) {
    crate::metrics::series(case, count, &mut times);
    let tail = p95(&mut times);
    let median = times[(times.len() - 1) / 2];
    println!("{case},{count},{:.3},{:.3}", ms(median), ms(tail));
}

fn verify_rows(index: &ListIndex, ids: &[ReferenceId], rows: &[ListRow]) -> Result {
    if ids.len() != rows.len() {
        return Err("unexpected projected row count".into());
    }
    for (id, row) in ids.iter().zip(rows) {
        let number = u32::try_from(id.0)?;
        let slot = slot(number);
        let work = bibliography(number, false);
        if row.id != *id
            || row.key != format!("ref{number:06}")
            || row.kind != work.kind
            || row.title != work.title
            || row.author != format!("\u{5c71}\u{7530} A{}", slot % 100)
            || row.year != work.year.ok_or("missing fixture year")?.to_string()
            || Some(&row.container) != work.container_title.as_ref()
            || Some(&row.doi) != work.doi.as_ref()
            || Some(&row.pmid) != work.pmid.as_ref()
            || row.trash.is_some()
            || row.pdf != ListPdf::None
            || !row.volume.is_empty()
            || !row.issue.is_empty()
            || !row.pages.is_empty()
            || row.labels.len() != 2
        {
            return Err("unexpected projected row".into());
        }
        for name in [
            format!("Topic {}", slot % 10),
            format!("Stage {}", slot / 10 % 2),
        ] {
            if !index
                .labels
                .iter()
                .any(|label| label.name == name && row.labels.contains(&label.id))
            {
                return Err("unexpected projected membership".into());
            }
        }
    }
    Ok(())
}

pub(super) fn measure(
    library: &mut Library<SqliteStore>,
    count: u32,
    repeats: u32,
    rich: bool,
) -> Result {
    // Derive the expected ordering and matches independently of SQLite.
    let all: Vec<_> = (1..=count).map(|n| ReferenceId(i64::from(n))).collect();
    let year = |slot: usize| 1986 + slot / 20 % 40;
    let mut sorted = all.clone();
    sorted.sort_by_key(|id| Reverse(year(slot(id.0 as u32))));
    let phq: Vec<_> = (1..=count)
        .filter(|&n| slot(n).is_multiple_of(10))
        .map(|n| ReferenceId(i64::from(n)))
        .collect();
    let sparse: Vec<_> = (1..=count)
        .filter(|&n| slot(n) < 100 || (rich && n == 3))
        .map(|n| ReferenceId(i64::from(n)))
        .collect();
    let matches: Vec<_> = (1..=count)
        .filter(|&n| {
            let s = slot(n);
            (2018..=2023).contains(&year(s)) && s % 10 < 2
        })
        .map(|n| ReferenceId(i64::from(n)))
        .collect();

    println!("projection,count,p50_ms,p95_ms");
    let clear = SearchFilter::TitleContains("");
    for (name, filter, sort, expected) in [
        ("all", clear, SearchSort::Registration, &all),
        (
            "phq",
            SearchFilter::TitleContains("phq-9"),
            SearchSort::Registration,
            &phq,
        ),
        (
            "advanced",
            SearchFilter::Advanced(QUERY),
            SearchSort::Registration,
            &matches,
        ),
        (
            "advanced_sparse",
            SearchFilter::Advanced(SPARSE),
            SearchSort::Registration,
            &sparse,
        ),
        ("year", clear, SearchSort::YearDescending, &sorted),
    ] {
        let mut indices = Vec::new();
        let mut combined = Vec::new();
        for generation in 0..=repeats {
            let mut query = request(filter, 0, u64::from(generation));
            query.sort = sort;
            let start = Instant::now();
            let index = library.list_index(query, ListScope::Active(None))?;
            indices.push(start.elapsed());
            let ids = &index.ids[prefetch(0, index.ids.len())];
            let rows = library.list_rows(ids, false)?;
            combined.push(start.elapsed());
            if index.ids != *expected {
                return Err(format!("unexpected IDs for {name}").into());
            }
            verify_rows(&index, ids, &rows)?;
        }
        report(&format!("list_index_{name}"), expected.len(), indices);
        report(
            &format!("index_and_rows_{name}"),
            prefetch(0, expected.len()).len(),
            combined,
        );
    }

    let index = library.list_index(request(clear, 0, 1), ListScope::Active(None))?;
    if index.ids != all {
        return Err("unexpected IDs before scrolling".into());
    }
    scroll(library, &index, repeats)?;
    columns(library, &all, repeats)?;
    let mut details = Vec::new();
    for i in 0..=repeats {
        let id = all[(all.len() / 2 + i as usize) % all.len()];
        let start = Instant::now();
        let detail = library.detail(id)?.ok_or("missing detail")?;
        details.push(start.elapsed());
        let n = u32::try_from(id.0)?;
        if detail.id != id
            || detail.citation_key.as_str() != format!("ref{n:06}")
            || detail.bibliography != bibliography(n, rich)
        {
            return Err("unexpected detail".into());
        }
    }
    report("detail", 1, details);
    Ok(())
}

fn scroll(library: &mut Library<SqliteStore>, index: &ListIndex, repeats: u32) -> Result {
    let mut state = SEED;
    let total = index.ids.len();
    for (name, position) in [
        ("first", Some(0)),
        ("middle", Some(total / 2)),
        ("last", Some(total - 1)),
        ("random", None),
    ] {
        let mut samples = Vec::new();
        let mut size = 0;
        for _ in 0..=repeats {
            let pos = position.unwrap_or_else(|| {
                // Exclude the outer blocks so all random windows are full.
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let block = PAGE as usize;
                block + state as usize % total.saturating_sub(2 * block).max(1)
            });
            let ids = &index.ids[prefetch(pos, total)];
            let start = Instant::now();
            let rows = library.list_rows(ids, false)?;
            samples.push(start.elapsed());
            size = ids.len();
            verify_rows(index, ids, &rows)?;
        }
        report(&format!("list_rows_{name}"), size, samples);
    }
    Ok(())
}
// Fixture-only keys, independent of the SQL ordering implementation. Stable
// sorting keeps IDs ascending when the key is repeated or absent.
fn column_key(column: SortColumn, id: ReferenceId) -> String {
    let n = id.0 as u32;
    let s = slot(n);
    match column {
        SortColumn::Title => bibliography(n, false).title.to_lowercase(),
        SortColumn::Year => (1986 + s / 20 % 40).to_string(),
        SortColumn::Lead => format!("a{}", s % 100),
        SortColumn::Publication => format!("journal {}", s % 23),
        SortColumn::Tag => format!("{}{}", s / 10 % 2, s % 10),
        SortColumn::Key | SortColumn::Pmid => format!("{n:08}"),
        SortColumn::Doi => n.to_string(),
        SortColumn::Type
        | SortColumn::Volume
        | SortColumn::Issue
        | SortColumn::Pages
        | SortColumn::Pdf => String::new(),
    }
}

fn columns(library: &mut Library<SqliteStore>, all: &[ReferenceId], repeats: u32) -> Result {
    let clear = SearchFilter::TitleContains("");
    let filtered = SearchFilter::TitleContains("phq-9");
    let mut cases = Vec::new();
    for column in SortColumn::ALL {
        for direction in [SortDirection::Ascending, SortDirection::Descending] {
            cases.push(vec![(column, direction)]);
        }
    }
    let year = (SortColumn::Year, SortDirection::Descending);
    let lead = (SortColumn::Lead, SortDirection::Ascending);
    let title = (SortColumn::Title, SortDirection::Ascending);
    cases.extend([vec![year, lead, title], vec![lead, year, title]]);

    for rules in cases {
        let name = rules
            .iter()
            .map(|(column, direction)| {
                let suffix = match direction {
                    SortDirection::Ascending => "asc",
                    SortDirection::Descending => "desc",
                };
                format!("{}_{suffix}", column.field())
            })
            .collect::<Vec<_>>()
            .join("_");
        let mut expected = all.to_vec();
        // Stable passes from lowest to highest priority preserve ID ties.
        for &(column, direction) in rules.iter().rev() {
            if direction == SortDirection::Ascending {
                expected.sort_by_cached_key(|id| column_key(column, *id));
            } else {
                expected.sort_by_cached_key(|id| Reverse(column_key(column, *id)));
            }
        }
        let mut query = request(clear, 0, 0);
        query.sort = SearchSort::from_rules(&rules).ok_or("invalid benchmark order")?;
        let mut indices = Vec::new();
        let mut combined = Vec::new();
        for generation in 0..=repeats {
            query.generation = u64::from(generation);
            let start = Instant::now();
            let index = library.list_index(query, ListScope::Active(None))?;
            indices.push(start.elapsed());
            let ids = &index.ids[prefetch(0, index.ids.len())];
            let rows = library.list_rows(ids, false)?;
            combined.push(start.elapsed());
            if index.ids != expected {
                return Err(format!("unexpected ordering for {name}").into());
            }
            verify_rows(&index, ids, &rows)?;
        }
        println!("first_order_{name}_ms={:.3}", ms(indices[0]));
        report(&format!("order_{name}"), all.len(), indices);
        report(
            &format!("rows_{name}"),
            prefetch(0, all.len()).len(),
            combined,
        );
        let mut pages = Vec::new();
        for offset in [0, all.len() / 2] {
            query.offset = offset as u32;
            let start = Instant::now();
            let result = library.browse(query, None)?;
            pages.push(start.elapsed());
            let end = (offset + PAGE as usize).min(all.len());
            verify(
                &result,
                all.len() as u32,
                &expected[offset..end],
                query.generation,
            )?;
        }
        query.offset = 0;
        query.filter = filtered;
        expected.retain(|id| slot(id.0 as u32).is_multiple_of(10));
        let start = Instant::now();
        let actual = library.list_index(query, ListScope::Active(None))?;
        let elapsed = start.elapsed();
        if actual.ids != expected {
            return Err(format!("wrong filtered order for {name}").into());
        }
        println!(
            "check_{name} first_ms={:.3} middle_ms={:.3} phq_ms={:.3}",
            ms(pages[0]),
            ms(pages[1]),
            ms(elapsed)
        );
    }
    Ok(())
}
