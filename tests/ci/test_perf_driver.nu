use std/assert
use ../../scripts/qa/performance.nu [components prepare]

def main []: nothing -> nothing {
    for case in [Q03 Q04 S02 S03] {
        let command = components $case | where name == 'Runtime tests' | first | get args
        for arg in [crates/reference-runtime/Cargo.toml '--no-run' '--locked' '--lib'] {
            assert ($arg in $command)
        }
    }
    $env.CARGO_BUILD_TARGET = 'x86_64-unknown-linux-gnu'
    assert equal (components L01 L02 L03 | get name) ['Desktop dependencies' 'Desktop (debug)' 'Desktop QA (debug)']
    for cases in [
        [Q01]
        [Q02]
        [L01 Q01 M01-docx]
    ] {
        let groups = components ...$cases
        let dependencies = $groups | where name == 'Desktop dependencies'
        assert equal ($dependencies | length) 1
        assert equal (
            $groups
            | first
            | get args
            | str join ' '
        ) 'metadata --locked --format-version 1 --features scrinium-bib/library --filter-platform x86_64-unknown-linux-gnu'
    }
    assert ('Desktop dependencies' not-in (components S01 S02 S03 A01 | get name))
    for case in [
        Q02
        M01-docx
        M01-odt
        M02
        T01
        control
    ] {
        let command = components $case | where name == 'Desktop QA (debug)' | first | get args
        assert equal $command [
            build
            '--locked'
            '-p'
            scrinium-e2e
            '--bin'
            desktop-qa
        ]
    }
    assert equal (
        components S01 S02
        | where name == 'Storage tests'
        | first
        | get args
        | last 6
    ) [
        '--test'
        transfer
        '--test'
        attachments
        '--test'
        backup
    ]
    let tmp = mktemp --directory | str trim
    try {
        $env.GITHUB_STEP_SUMMARY = ($tmp | path join summary)
        let fail = {|args|
            if '--example' in $args { error make --unspanned 'failed citation build' }
        }
        assert error { prepare [Q01 Q02 Q03] $fail --record }
        let report = open --raw $env.GITHUB_STEP_SUMMARY
        assert ($report =~ 'Desktop .debug. \| [0-9.]+ \| OK')
        assert ($report =~ 'Reference CLI .release. \| [0-9.]+ \| OK')
        assert ($report =~ 'Citation example .debug. \| [0-9.]+ \| Failed')
        assert ('Runtime tests' not-in $report)
        assert ('PERF_RESULT' not-in $report)
    } finally {
        rm --recursive $tmp
    }
    print "Performance build selection verified"
}
