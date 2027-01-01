use ../read.nu [read-text read-config]
use std/assert
use ../../scripts/qa/registration.nu [check-suites check-table]

def main []: nothing -> nothing {
    let policy = read-config qa/policy.toml
    let tasks = (read-config mise.toml).tasks
    let manual = read-text docs/qa-ja.md
    check-table $manual $policy.check
    assert error { check-table ($manual | str replace --all qa:docs other) $policy.check }
    assert error { check-table $manual ($policy.check | drop) }
    let paths = git ls-files --cached --others --exclude-standard -z -- tests crates | split row (char nul) | compact --empty
    let config = {tasks: $tasks, policy: $policy}
    check-suites $paths $config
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
                if ($line | str starts-with 'cargo nextest run') { $"($line) ($option)" } else { $line }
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
