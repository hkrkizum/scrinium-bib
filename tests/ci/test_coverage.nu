use std/assert
use ../read.nu [read-config read-text]
use ../../scripts/qa/coverage.nu [coverage-groups measured-binaries]
use ../../scripts/qa/coverage-report.nu [aggregate write-report]

def check-lines []: nothing -> nothing {
    let file = {|path, hits, total| {
        filename: ($env.PWD | path join $path)
        summary: {
            lines: {covered: $hits, count: $total}
        }
    } }
    let a = do $file crates/a/src/lib.rs 1 1
    let b = do $file crates/b/src/model.rs 2 9
    let all = [
        $a
        $b
        (do $file crates/a/tests/fixture.rs 10 10)
        (do $file crates/b/src/tests.rs 10 10)
        (do $file crates/b/src/model/tests/nested.rs 10 10)
        (do $file crates/b/src/model_test.rs 10 10)
        (do $file crates/b/src/more_tests.rs 10 10)
        (do $file crates/b/build.rs 10 10)
        (do $file crates/scrinium-qa/src/lib.rs 10 10)
        (do $file other/crates/a/src/lib.rs 10 10)
        (do $file target/build/a/out/src/code.rs 10 10)
    ]
    let report = aggregate $all a b
    assert equal $report.totals {covered: 3, count: 10, percent: 30.0}
    assert equal $report.packages.covered [1 2]
    assert equal $report.files.path [crates/a/src/lib.rs crates/b/src/model.rs]
    for broken in [
        [$a]
        [$a $a $b]
        [
            $a
            $b
            ($a | update filename crates/a/src/lib.rs)
        ]
        [
            $a
            (do $file crates/b/src/lib.rs 0 0)
        ]
        [
            $a
            (do $file crates/b/src/lib.rs (-1) 10)
        ]
        [
            $a
            (do $file crates/b/src/lib.rs 4 3)
        ]
        [
            $a
            (do $file crates/b/src/lib.rs 1.1 3)
        ]
    ] {
        assert error { aggregate $broken a b }
    }
    let tmp = mktemp --directory
    try {
        let result = {
            sha: ('a' | fill --width 64 --character a)
            day: '2026-07-01'
            run: '123'
            seed: '42'
            cases: '512'
            rust: 'rustc 1.100.1'
            llvm: 'LLVM version 23'
            tests: [demo::test]
        } | write-report $tmp $report
        let svg = open --raw ($tmp | path join coverage.svg)
        assert equal ($svg | from xml | get tag) svg
        assert ('30.0%' in $svg and '2026-07-01' in $svg)
        assert ('30.0%' in $result and '3 / 10' in $result)
        let page = open --raw ($tmp | path join summary.md)
        assert ('30.0%' in $page and 'report.json' in $page)
        assert equal (open ($tmp | path join report.json) | get totals.count) 10
    } finally { rm --recursive $tmp }
}

def check-measurement []: nothing -> nothing {
    let groups = coverage-groups
    let names = $groups.packages | flatten | sort
    assert equal ($names | length) 13
    let target = read-config Cargo.toml | get workspace.members | path basename | where $it not-in [scrinium-e2e scrinium-qa] | sort
    assert equal $names $target
    assert equal $groups.id [core product]
    let known = {ignored: false}
    let ignored = {ignored: true}
    let suites = {
        one: {
            binary-path: /tmp/one
            testcases: {first: $known, second: $ignored}
        }
        two: {
            binary-path: /tmp/two
            testcases: {last: $ignored}
        }
    }
    let core = measured-binaries $suites one.profraw
    assert equal $core.tests [one::first]
    let all = measured-binaries $suites --include-ignored one.profraw two.profraw
    assert equal $all.tests [one::first one::second two::last]
    assert error { measured-binaries $suites }
    assert error { measured-binaries $suites one.profraw --include-ignored }
}

def check-workflow []: nothing -> nothing {
    let policy = try {
        read-text .github/workflows/coverage.yml | from yaml
    } catch {|err|
        error make $err.raw
    }
    assert equal $policy.on.schedule.cron ['47 18 * * 3']
    assert ('workflow_dispatch' in $policy.on)
    assert ('pull_request' not-in $policy.on)
    assert equal $policy.permissions {contents: read}
    let measure = $policy.jobs.measure
    let deploy = $policy.jobs.deploy
    assert ('permissions' not-in $measure)
    assert equal $measure.runs-on ubuntu-24.04
    assert equal $deploy.needs measure
    assert equal $deploy.permissions {contents: write}
    assert ('success()' in $deploy.if)
    assert equal $policy.on.push.branches [review/82-architecture-qa]
    assert ('.github/workflows/coverage.yml' in $policy.on.push.paths)
    assert ('scripts/qa/coverage*.nu' in $policy.on.push.paths)
    assert ('main' not-in $policy.on.push.branches)
    assert ("github.ref == 'refs/heads/main'" in $deploy.if)
    assert ("github.repository == 'hkrkizum/scrinium-bib'" in $deploy.if)
    let calls = $measure.steps | where uses? == ./.github/actions/setup
    assert equal $calls.with [
        {profile: desktop, lane: desktop, save-cache: 'false'}
    ]
    let task = read-config mise.toml | get tasks.coverage:rust
    assert equal $task.run 'nu --no-config-file scripts/qa/coverage.nu'
    let script = $measure.steps | get --optional run | str join (char nl)
    assert ('mise run coverage:rust' in $script)
}

def publish-fixture [ref: string]: nothing -> nothing {
    try { git push --quiet origin $ref } catch {|err| error make $err.raw }
}

# No network or real Git index can be reached by this fixture.
def check-publication []: nothing -> nothing {
    hide-env --ignore-errors GIT_DIR GIT_INDEX_FILE GIT_WORK_TREE GIT_COMMON_DIR GIT_OBJECT_DIRECTORY GIT_ALTERNATE_OBJECT_DIRECTORIES
    load-env {
        GIT_CONFIG_GLOBAL: /dev/null
        GIT_CONFIG_NOSYSTEM: '1'
        GIT_ALLOW_PROTOCOL: file
    }
    let base = $env.PWD
    let script = $base | path join scripts ci publish-coverage.nu
    let tmp = mktemp --directory
    try {
        cd $tmp
        git init --quiet --bare --object-format=sha256 --initial-branch=main remote.git
        git init --quiet --object-format=sha256 --initial-branch=main local
        cd local
        git config user.name Tester
        git config user.email test@example.org
        git remote add origin ../remote.git
        git commit --quiet --allow-empty -m first
        publish-fixture main
        let sha = git rev-parse HEAD | str trim
        mkdir site
        {sha: $sha} | to json | save --raw site/report.json
        'first' | save site/summary.md
        'badge' | save site/coverage.svg
        'do not publish' | save site/other
        let publish = {||
            nu --no-config-file $script site | complete
        }
        let first = do $publish
        assert equal $first.exit_code 0 $first.stderr
        assert equal (git ls-tree --name-only origin/coverage | lines) [coverage.svg report.json summary.md]
        assert equal (git rev-list --count origin/coverage | str trim) '1'
        'second' | save --force site/summary.md
        let second = do $publish
        assert equal $second.exit_code 0 $second.stderr
        assert equal (git show origin/coverage:summary.md | str trim) second
        assert equal (git rev-parse HEAD | str trim) $sha
        {sha: bad} | to json | save --force --raw site/report.json
        assert ((do $publish).exit_code != 0)
        {sha: $sha} | to json | save --force --raw site/report.json
        git switch --quiet --detach origin/coverage
        git commit --quiet --allow-empty -m unrelated
        publish-fixture HEAD:coverage
        git switch --quiet main
        assert ((do $publish).exit_code != 0)
    } finally {
        cd $base
        rm --recursive $tmp
    }
}

def main []: nothing -> nothing {
    check-lines
    check-measurement
    check-workflow
    check-publication
    print "Coverage source, execution and publication checks passed"
}
