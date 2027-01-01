use std/assert
use ../../scripts/qa/plan.nu [schedule validate run-plan]

def main []: nothing -> nothing {
    let policy = open qa/policy.toml
    let tasks = (open mise.toml).tasks
    validate $policy $tasks
    let fast = schedule $policy fast | get id
    let full = schedule $policy full | get id
    for id in [
        format
        clippy:core
        lint:rust-policy
        qa:docs
        qa:repository
        lint:ci
        qa:automation:rust
    ] {
        assert ($id in $fast) $id
    }
    for id in [
        'qa:setup'
        'qa:test:core'
        'test:PR'
        'runtime:check'
        'library:check'
        'pdf:check'
        'compare:check'
        'test:experiments'
        'qa:without-docs'
        'lint:bylaw'
        'deny:local'
        audit
        'qa:audit:adapters'
        'e2e:build'
        'e2e:desktop'
        'e2e:pandoc'
        'perf:quick'
        'perf:manuscripts'
    ] {
        assert ($id in $full and $id not-in $fast) $id
    }
    assert equal ($full | uniq) $full
    assert equal ($full | where $it in $fast) $fast
    assert equal ($full | last 5) ['e2e:build' 'e2e:desktop' 'e2e:pandoc' 'perf:quick' 'perf:manuscripts']
    assert equal (schedule $policy external | get id | sort) ['library:verify-model' 'test:quarto']
    for id in (
        $policy.performance.separate
        | append [test:quarto library:verify-model dist:linux]
    ) {
        assert ($id not-in $full)
    }
    let checks = $policy.check
    for wrong in [
        []
        ($checks | append $checks.0)
        ($checks | where id != 'qa:docs')
        ($checks | update 0.status disabled)
        ($checks | update 0.task 'unknown')
    ] {
        assert error { validate ($policy | update check $wrong) $tasks }
    }
    for id in [qa:docs test:quarto library:verify-model windows] {
        let index = $checks | enumerate | where item.id == $id | first | get index
        let swapped = $checks | update $index {|row| $row | update task 'version:check' }
        assert error { validate ($policy | update check $swapped) $tasks }
        let wrong_os = $checks | update $index {|row| $row | update os 'ubuntu-22.04' }
        assert error { validate ($policy | update check $wrong_os) $tasks }
    }
    for wrapper in [external:quarto external:verify-model] {
        let swapped = $tasks | update $wrapper {run: 'nu --no-config-file scripts/release/release_version.nu check'}
        assert error { validate $policy $swapped }
    }
    assert error { validate $policy ($tasks | reject 'qa:docs') }
    assert error { validate $policy ($tasks | update qa:docs.run '') }
    assert error { schedule $policy missing }
    let file = mktemp
    try {
        hide-env --ignore-errors GITHUB_STEP_SUMMARY
        let last_two = schedule $policy full | last 2
        assert error { run-plan $last_two $file {|task| if $task == 'perf:manuscripts' {error make --unspanned "failed"} } }
        assert equal (open --raw $file | lines) ['perf:quick']
        assert error { run-plan $last_two $file {|task| null } }
    } finally { rm $file }
    print 'QA scope, inventory and successful executions verified.'
}
