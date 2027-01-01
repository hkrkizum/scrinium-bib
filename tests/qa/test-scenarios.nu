use ../read.nu [read-text read-config]
# Keep the order of the recorded workflow independent from the driver's output.
use std/assert

def check [rows: list<any>, source: string]: nothing -> nothing {
    let suites = $rows | get suite | uniq
    assert equal $suites [library manuscripts]
    assert equal (
        $rows
        | get id
        | uniq
        | length
    ) 30
    assert equal ($rows | length) 30
    let dispatch = $source | parse --regex 'scenario\(\s*d,\s*"(?<id>[^"]+)"'
    assert equal $dispatch.id $rows.id
    for row in $rows {
        assert ($row.id | str starts-with $"($row.suite).")
        assert equal $row.owner 'desktop-qa'
        assert (
            ($row.observation | is-not-empty) and ($row.function | is-not-empty) and ($row.source | str ends-with '.py')
        )
    }
}

def main []: nothing -> nothing {
    let rows = (read-config tests/qa/scenarios.toml).scenario
    let source = read-text crates/scrinium-e2e/src/scenarios.rs
    check $rows $source
    for bad in [
        ($rows | drop)
        ($rows | append ($rows | first))
        ($rows | update 0.owner 'legacy')
    ] {
        assert error { check $bad $source }
    }
    assert error { check $rows ($source | str replace --all 'library.references' 'library.something') }
    print $"Verified ($rows | length) legacy observations against Rust dispatch"
}
