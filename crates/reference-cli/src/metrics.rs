//! Reproducible workload parameters, measurements and expected results.
use reference_application::{BrowsePage, SearchFilter, SearchRequest, SearchSort};
use reference_domain::ReferenceId;
use std::time::Duration;

pub(crate) type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;
pub(crate) const PAGE: u32 = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Profile {
    Standard,
    Rich,
    Skew,
}

pub(crate) const SEED: u32 = 17;

// A coprime stride permutes all 100,000 slots.
pub(crate) fn slot(number: u32) -> usize {
    ((u64::from(number) * 48_271 + u64::from(SEED)) % 100_000) as usize
}

pub(crate) fn request(filter: SearchFilter<'_>, offset: u32, generation: u64) -> SearchRequest<'_> {
    SearchRequest {
        filter,
        sort: SearchSort::Registration,
        offset,
        limit: PAGE,
        generation,
    }
}

pub(crate) fn verify(
    page: &BrowsePage,
    total: u32,
    expected: &[ReferenceId],
    generation: u64,
) -> Result {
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

pub(crate) fn ms(value: Duration) -> f64 {
    value.as_secs_f64() * 1000.0
}

pub(crate) fn p95(samples: &mut [Duration]) -> Duration {
    samples.sort_unstable();
    samples[(samples.len() * 95).div_ceil(100) - 1]
}

// Names are fixed by the fixture. Numeric sample arrays supplement the legacy
// tables only for the test driver. Keep the first call out of warm percentiles.
pub(crate) fn series(case: &str, count: usize, samples: &mut Vec<Duration>) -> Duration {
    let first = samples.remove(0);
    if std::env::var_os("SCRINIUM_PERF_JSON").is_some() {
        let values: Vec<_> = samples.iter().copied().map(ms).collect();
        println!(
            "PERF_SERIES {{\"metric\":\"{case}\",\"rows\":{count},\"first_ms\":{},\"samples_ms\":{values:?}}}",
            ms(first)
        );
    }
    first
}
