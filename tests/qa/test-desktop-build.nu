use std/assert
use ../read.nu read-config

# Exercise the build entry points without downloading or compiling crates.
def main []: nothing -> nothing {
    let tasks = (read-config mise.toml).tasks
    for name in [library library:build perf:styles clippy:desktop product:check] {
        let task = $tasks | get --optional $name
        assert ('library:prepare' in ($task.depends? | default [])) $name
    }
    assert ('clippy:desktop' in $tasks.library:check.depends)
    assert equal $tasks.library:prepare.run 'nu --no-config-file scripts/build/desktop.nu'
    let temp = mktemp --directory
    try {
        let cargo = $temp | path join cargo
        '#!/usr/bin/env -S nu --no-config-file
def --wrapped main [...args: string] {
    let command = $args | str join " "
    $"($command)\n" | save --append --raw $env.CALLS
    if "--filter-platform" in $args and $env.FAIL_METADATA? == "1" { exit 12 }
    if ($args | first) == "metadata" {
        print ({target_directory: $env.MOCK_ROOT} | to json --raw)
    }
    if ($args | first) == "build" and "scrinium-bib" in $args { exit 13 }
}
' | save --raw $cargo
        chmod +x $cargo
        load-env {
            PATH: ($env.PATH | prepend $temp)
            CALLS: ($temp | path join events)
            MOCK_ROOT: $temp
            CARGO_BUILD_TARGET: x86_64-unknown-linux-gnu
        }
        hide-env --ignore-errors SCRINIUM_QA_BUILT FAIL_METADATA
        let expected = 'metadata --locked --format-version 1 --features scrinium-bib/library --filter-platform x86_64-unknown-linux-gnu'
        let setup = nu --no-config-file scripts/build/desktop.nu | complete
        assert equal $setup.exit_code 0 $setup.stderr
        assert equal (open --raw $env.CALLS | lines) [$expected]
        for action in [build manuscripts] {
            '' | save --raw --force $env.CALLS
            let exit = nu --no-config-file scripts/qa/e2e.nu $action | complete
            assert ($exit.exit_code != 0)
            let events = open --raw $env.CALLS | lines | where $it !~ '--no-deps'
            assert equal ($events | first) $expected
            assert (($events | last) =~ '^build .*--bin scrinium-bib$')
        }
        '' | save --raw --force $env.CALLS
        $env.FAIL_METADATA = '1'
        let failure = nu --no-config-file scripts/qa/e2e.nu build | complete
        assert ($failure.exit_code != 0)
        assert equal (open --raw $env.CALLS | lines | where $it !~ '--no-deps') [$expected]
        hide-env CARGO_BUILD_TARGET FAIL_METADATA
        '' | save --raw --force $env.CALLS
        let host = rustc --print host-tuple | str trim
        let native = nu --no-config-file scripts/build/desktop.nu | complete
        assert equal $native.exit_code 0 $native.stderr
        assert equal (open --raw $env.CALLS | lines) [
            ($expected | str replace x86_64-unknown-linux-gnu $host)
        ]
    } finally {
        rm --recursive $temp
    }
}
