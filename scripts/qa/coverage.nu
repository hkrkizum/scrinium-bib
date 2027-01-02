use ../build/desktop.nu prepare-desktop
use external.nu acquire
use nextest.nu verified-suites
use coverage-report.nu [aggregate write-report]

# Match the core and product policies. Never enable the core's opt-in tests.
export def coverage-groups []: nothing -> table {
    let workspace = try {
        open Cargo.toml | get workspace
    } catch {|err|
        error make $err.raw
    }
    let packages = $workspace.members | path basename | where $it not-in [scrinium-e2e scrinium-qa]
    let defaults = $workspace.default-members | path basename
    [
        {
            id: core
            packages: ($packages | where $it in $defaults)
        }
        {
            id: product
            packages: ($packages | where $it not-in $defaults)
        }
    ]
}

# A raw profile is shared across processes of the same executable (%m).
export def measured-binaries [suites: record, --include-ignored, ...profiles: string]: nothing -> record {
    let binaries = $suites | transpose name suite | each {|item|
        let tests = $item.suite.testcases | transpose name test | where $include_ignored or not $it.test.ignored | each {|case| $"($item.name)::($case.name)" }
        if ($tests | is-not-empty) {
            {path: $item.suite.binary-path, tests: $tests}
        }
    }
    if ($binaries | is-empty) or ($profiles | uniq | length) < ($binaries | length) {
        error make --unspanned 'Missing LLVM profiles for executed binaries'
    }
    {
        objects: $binaries.path
        tests: ($binaries.tests | flatten | sort)
    }
}

# Rust's own LLVM tools must match the profile format of the pinned compiler.
def tools [tmp: path]: nothing -> string {
    let version = '1.100.1'
    let stem = $"llvm-tools-($version)-x86_64-unknown-linux-gnu"
    let local = 'target/qa-external' | path join $"($stem).tar.xz" | path expand
    try {
        let channel = open rust-toolchain.toml | get toolchain.channel
        if $channel != $version or not (rustc --version | str starts-with $"rustc ($version) ") or (rustc --print host-tuple | str trim) != x86_64-unknown-linux-gnu {
            error make --unspanned "Coverage requires pinned Rust and matching Linux x86_64 LLVM tools"
        }
        mkdir ($local | path dirname)
        acquire {
            url: $"https://static.rust-lang.org/dist/2026-11-27/($stem).tar.xz"
            sha256: '0b5daa0ac9606041741552495a5bd8824623afe723a05d7f5deb657264c696bd'
        } $local
        tar -C $tmp -xf $local --strip-components=5 --wildcards '*/bin/llvm-cov' '*/bin/llvm-profdata' '*/lib/libLLVM*'
        $tmp | path join bin
    } catch {|err| error make $err.raw }
}

def measure [group: record, tmp: path]: nothing -> record {
    let product = $group.id == product
    let options = if $product { ['--all-targets' '--run-ignored' all] } else { [] }
    let selection = $group.packages | each {|name| ['-p' $name] } | flatten
    let raw = $tmp | path join $group.id
    try {
        mkdir $raw
        $env.LLVM_PROFILE_FILE = $raw | path join %m.profraw
        let suites = verified-suites -- ...[
            '--locked'
            ...$selection
            ...$options
            '--ignore-default-filter'
            '--no-tests'
            fail
        ]
        let profiles = glob ($raw | path join '*.profraw') | sort
        let result = measured-binaries $suites --include-ignored=$product ...$profiles
        $result | insert profiles $profiles
    } catch {|err| error make $err.raw }
}

# Use one fresh build and profile tree. Only workspace crates are instrumented.
def main []: nothing -> string {
    let tmp = mktemp --directory
    try {
        let bin = tools $tmp
        let profdata = $bin | path join llvm-profdata
        let cov = $bin | path join llvm-cov
        let version = ^$cov --version | lines | where $it =~ 'LLVM version' | first | str trim
        prepare-desktop
        let wrapper = $tmp | path join coverage-rustc
        '#!/usr/bin/env -S nu --no-config-file
def --wrapped main [compiler: string, ...args: string] {
    if "build_script_build" in $args { exec $compiler ...$args }
    exec $compiler ...$args "-C" instrument-coverage
}
' | save --raw $wrapper
        chmod +x $wrapper
        load-env {
            CARGO_TARGET_DIR: ($tmp | path join target)
            CARGO_INCREMENTAL: '0'
            RUSTC_WORKSPACE_WRAPPER: $wrapper
            PROPTEST_CASES: ($env.PROPTEST_CASES? | default '512')
            PROPTEST_RNG_SEED: ($env.PROPTEST_RNG_SEED? | default '83')
        }
        let groups = coverage-groups
        let batch = $groups | each {|group| measure $group $tmp }
        let objects = $batch.objects | flatten | uniq | each {|path| ['-object' $path] } | flatten
        let merged = $tmp | path join tests.profdata
        ^$profdata merge -sparse -o $merged ...($batch.profiles | flatten)
        # Export physical lines once, after counter merging. A broken export
        # must never be mistaken for a complete stream with fewer files.
        let export = ^$cov export -format=lcov -skip-functions -skip-branches $"-instr-profile=($merged)" ...$objects | complete
        if $export.exit_code != 0 { error make --unspanned $"LLVM export failed: ($export.stderr)" }
        hide-env --ignore-errors RUSTC_WORKSPACE_WRAPPER LLVM_PROFILE_FILE
        let files = $export.stdout | cargo run --quiet --locked -p scrinium-qa --bin qa-tool -- coverage | from json
        let report = aggregate $files ...($groups.packages | flatten)
        let parent = 'target/coverage' | path expand
        mkdir $parent
        let site = mktemp --directory --tmpdir-path $parent report-XXXXXXXX
        let receipt = {
            sha: (git rev-parse HEAD | str trim)
            day: (date now | date to-timezone UTC | format date %Y-%m-%d)
            run: ($env.GITHUB_RUN_ID? | default '0')
            seed: $env.PROPTEST_RNG_SEED
            cases: $env.PROPTEST_CASES
            rust: (rustc --version | str trim)
            llvm: $version
            tests: ($batch.tests | flatten | sort)
        } | write-report $site $report
        if $env.GITHUB_STEP_SUMMARY? != null {
            $"($receipt)\n" | save --append --raw $env.GITHUB_STEP_SUMMARY
        }
        if $env.GITHUB_OUTPUT? != null {
            $"site=($site)\n" | save --append --raw $env.GITHUB_OUTPUT
        }
        $"($receipt)\nCoverage files: ($site)"
    } finally { rm --recursive $tmp }
}
