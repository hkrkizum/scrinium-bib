use ../read.nu [read-text read-config]
use std/assert
use ../../scripts/qa/nextest.nu [check-execution]
use ../../scripts/qa/registration.nu [check-suites check-table]

def verify-reports []: nothing -> nothing {
    let run = {
        ignored: false
        filter-match: {status: matches}
    }
    let ignored = {
        ignored: true
        filter-match: {status: mismatch, reason: ignored}
    }
    let suites = {
        cli: {
            status: listed
            testcases: {read: $run, write: $run, local: $ignored}
        }
        'cli::search': {
            status: listed
            testcases: {read: $run}
        }
        db: {
            status: listed
            testcases: {read: $run}
        }
        'db::bin/helper': {
            status: listed
            testcases: {}
        }
    }
    let xml = '<testsuites>
      <testsuite name="db"><testcase name="read"/></testsuite>
      <testsuite name="cli::search"><testcase name="read"/></testsuite>
      <testsuite name="cli"><testcase name="write"/><testcase name="read"/></testsuite>
    </testsuites>'
    check-execution $suites $xml
    let all = $xml | str replace '<testcase name="write"/>' '<testcase name="write"/><testcase name="local"/>'
    check-execution $suites $all --include-ignored
    assert error { check-execution $suites $xml --include-ignored }
    let filtered = $suites | update db.testcases.read.filter-match {status: mismatch, reason: expression}
    let omitted = $xml | str replace '<testsuite name="db"><testcase name="read"/></testsuite>' ''
    assert error { check-execution $filtered $omitted }
    assert error { check-execution ($suites | update db {status: skipped, testcases: {}}) $omitted }

    for change in [
        [from, to];
        ['name="db"', 'name="other"']
        ['name="cli::search"', 'name="cli::other"']
        ['<testcase name="write"/>', '']
        ['<testcase name="write"/>', '<testcase name="read"/>']
        ['<testcase name="write"/>', '<testcase name="write"><skipped/></testcase>']
        ['<testcase name="write"/>', '<testcase name="write"/><testcase name="local"/>']
    ] {
        let broken = $xml | str replace $change.from $change.to
        assert error { check-execution $suites $broken }
    }
    assert error { check-execution $suites <testsuites/> }
}

def main []: nothing -> nothing {
    verify-reports
    let policy = read-config qa/policy.toml
    let tasks = (read-config mise.toml).tasks
    let manual = read-text docs/qa-ja.md
    check-table $manual $policy.check
    assert error { check-table ($manual | str replace --all qa:docs other) $policy.check }
    assert error { check-table $manual ($policy.check | drop) }
    let paths = git ls-files --cached --others --exclude-standard -z -- tests crates | split row (char nul) | compact --empty
    let config = {tasks: $tasks, policy: $policy}
    check-suites $paths $config
    let commands = $tasks.lint:ci.run
    for suite in [
        'nu --no-config-file tests/ci/test_scope.nu'
        'python3 -B crates/reference-runtime/test_semantic_worker.py'
    ] {
        let display = $commands | each {|line| if $line == $suite { $"print '($line)'" } else { $line } }
        for altered in [
            $display
            ($commands | append $suite)
        ] {
            assert error { check-suites $paths ($config | update tasks.lint:ci.run $altered) }
        }
    }
    for option in [
        "-E 'package(=reference-cli)'" '--filterset=package(reference-cli)'
        '--lib'
        '--test registration'
        '--no-run'
        '--partition count:1/2'
        '--profile partial'
        only_one_test
        '-- --skip search'
    ] {
        for name in [qa:automation:rust qa:test:core product:check compare:check] {
            let task = $tasks | get --optional $name
            let altered = [$task.run] | flatten | each {|line|
                if ($line | str starts-with 'nu --no-config-file scripts/qa/nextest.nu -- ') { $"($line) ($option)" } else { $line }
            }
            let broken = $config | update tasks ($tasks | update $name ($task | update run $altered))
            assert error { check-suites $paths $broken }
        }
    }
    for edit in [
        [from, to];
        ['--exclude scrinium-qa', '-p scrinium-qa']
        ['--exclude scrinium-qa', '--exclude scrinium-e2e']
        ['--exclude scrinium-qa', '--exclude scrinium-qa --exclude typo']
        ['--workspace', '--workspace --lib']
        ['nu --no-config-file scripts/qa/nextest.nu -- ', 'cargo nextest run ']
        ['--no-tests fail', '--no-tests pass']
        ['--locked', '']
        ['cargo test --locked --doc', 'cargo test --locked --doc -p reference-cli']
    ] {
        let broken = $config | update tasks.qa:test:core.run {|entry|
            $entry.tasks.qa:test:core.run | each {|line| $line | str replace $edit.from $edit.to }
        }
        assert error { check-suites $paths $broken }
    }
    for name in [qa:automation:rust qa:test:core product:check compare:check] {
        let task = $tasks | get --optional $name
        let removed = [$task.run] | flatten | each {|line| $line | str replace ' --ignore-default-filter' '' }
        let incomplete = $config | update tasks ($tasks | update $name ($task | update run $removed))
        assert error { check-suites $paths $incomplete }
    }
    let without_guards = $tasks.product:check.run | where $it !~ 'cargo test --locked'
    assert error { check-suites $paths ($config | update tasks.product:check.run $without_guards) }
    let repeated = $tasks.compare:check.run | append ($tasks.compare:check.run | first)
    assert error { check-suites $paths ($config | update tasks.compare:check.run $repeated) }
    for flag in ['--all-targets' '-p reference-runtime' '--run-ignored all'] {
        let broken = $config | update tasks.product:check.run {|entry|
            $entry.tasks.product:check.run | each {|line| $line | str replace $flag '' }
        }
        assert error { check-suites $paths $broken }
    }
    for extra in [
        tests/qa/test-missing.nu
        tests/deeper/new/test.nu
        crates/new/Cargo.toml
        crates/nonstandard/Cargo.toml
        crates/another/tests/new.py
        crates/pdf-compare/legacy.py
    ] {
        assert error { check-suites ($paths | append $extra) $config }
    }
    let table = try { open qa/relocations.tsv } catch {|err| error make $err.raw }
    assert equal ($table.source | uniq | length) 98
    assert equal ($table | length) 98
    for row in $table {
        assert (($row.target | path type) == file) $"Missing target: ($row.target)"
        assert ($row.check in ($policy.check.id | append $policy.performance.separate))
    }
    print "Checked installed test suites, 98 paths and the QA manual."
}
