//! Product line coverage from a single merged LLVM run.
mod exclusions;

use crate::error::Result;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Component, Path},
};

#[cfg(test)]
mod tests;

fn filter(
    source: &str,
    records: impl IntoIterator<Item = (usize, u64)>,
) -> Result<BTreeMap<usize, bool>> {
    let mut lines = BTreeMap::new();
    let length = source.lines().count();
    for (line, hits) in records {
        if !(1..=length).contains(&line) || lines.insert(line, hits > 0).is_some() {
            return Err(format!("invalid or duplicate LLVM line {line}").into());
        }
    }
    let excluded = exclusions::test_lines(source)?;
    lines.retain(|line, _| !excluded.contains(line));
    Ok(lines)
}

// LLVM emits absolute SF paths, including the sysroot and fixtures imported
// through #[path]. Only open source files under the current crates directory.
fn source_file(root: &Path, file: &Path) -> bool {
    let Ok(path) = file.strip_prefix(root.join("crates")) else {
        return false;
    };
    path.components()
        .all(|part| matches!(part, Component::Normal(_)))
        && path
            .components()
            .nth(1)
            .is_some_and(|part| part.as_os_str() == "src")
        && path.extension().is_some_and(|extension| extension == "rs")
}

fn attribute<'a>(rows: &mut impl Iterator<Item = &'a str>, prefix: &str) -> Result<&'a str> {
    rows.next()
        .and_then(|row| row.strip_prefix(prefix))
        .filter(|data| !data.is_empty())
        .ok_or_else(|| format!("expected LCOV {prefix}").into())
}

fn totals<'a>(rows: &mut impl Iterator<Item = &'a str>, found: &str, hits: &str) -> Result<()> {
    let total = attribute(rows, found)?.parse::<u64>()?;
    if attribute(rows, hits)?.parse::<u64>()? > total {
        return Err("inconsistent LCOV summary".into());
    }
    Ok(())
}

/// Read the pinned llvm-cov LCOV subset with functions and branches skipped.
/// Count physical DA lines once. LF and LH can count instantiations separately.
pub fn read(root: &Path, lcov: &str) -> Result<Vec<Value>> {
    let mut files = Vec::new();
    let mut rows = lcov.lines().peekable();
    while rows.peek().is_some() {
        let file = Path::new(attribute(&mut rows, "SF:")?);
        totals(&mut rows, "FNF:", "FNH:")?;
        let mut records = Vec::new();
        while let Some(row) = rows.next_if(|line| line.starts_with("DA:")) {
            let (line, hits) = row[3..].split_once(',').ok_or("invalid DA record")?;
            records.push((line.parse()?, hits.parse()?));
        }
        totals(&mut rows, "LF:", "LH:")?;
        if records.is_empty() || rows.next() != Some("end_of_record") {
            return Err("empty or incomplete LCOV record".into());
        }
        if !source_file(root, file) {
            continue;
        }
        if !file.canonicalize()?.starts_with(root) {
            return Err("coverage source outside workspace".into());
        }
        let source = fs::read_to_string(file)?;
        let lines =
            filter(&source, records).map_err(|error| format!("{}: {error}", file.display()))?;
        let missed = lines
            .iter()
            .filter_map(|(line, hit)| (!hit).then_some(*line))
            .collect::<Vec<_>>();
        let count = lines.len();
        files.push(json!({
            "filename": file,
            "summary": {"lines": {"count": count, "covered": count - missed.len()}},
            "missed": missed
        }));
    }
    if files.is_empty() {
        return Err("empty LLVM export".into());
    }
    Ok(files)
}
