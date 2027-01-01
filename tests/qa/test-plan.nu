use std/assert
use ../../scripts/qa/plan.nu [schedule validate run-plan]

def main []: nothing -> nothing {
    let inputs = try {
        {
            policy: (open qa/policy.toml)
            tasks: (open mise.toml).tasks
        }
    } catch {|err| error make --unspanned $"Cannot load the QA plan: ($err.msg)" }
    let policy = $inputs.policy
    let tasks = $inputs.tasks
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
        qa:setup
        qa:test:core
        test:PR
        product:check
        compare:check
        test:experiments
        qa:without-docs
        lint:bylaw
        deny:local
        deny:product
        audit
        qa:audit:adapters
        e2e:build
        e2e:desktop
        e2e:pandoc
        perf:quick
        perf:manuscripts
    ] {
        assert ($id in $full and $id not-in $fast) $id
    }
    for task in [runtime:check library:check pdf:check] {
        assert ($task not-in $full)
    }
    assert ('--workspace' not-in $tasks.clippy:core.run)
    assert equal ($full | uniq) $full
    assert equal ($full | where $it in $fast) $fast
    assert equal ($full | last 5) [e2e:build e2e:desktop e2e:pandoc perf:quick perf:manuscripts]
    assert equal (schedule $policy external | get id | sort) [library:verify-model test:quarto]
    for id in (
        $policy.performance.separate
        | append [test:quarto library:verify-model dist:linux]
    ) {
        assert ($id not-in $full)
    }
    let checks = $policy.check
    for wrong in [
        []
        ($checks | append ($checks | first))
        ($checks | where id != qa:docs)
        ($checks | update 0.status disabled)
        ($checks | update 0.task unknown)
    ] {
        assert error { validate ($policy | update check $wrong) $tasks }
    }
    for id in [qa:docs test:quarto library:verify-model windows] {
        let index = $checks | enumerate | where item.id == $id | first | get index
        let swapped = $checks | update $index {|row| $row | update task version:check }
        assert error { validate ($policy | update check $swapped) $tasks }
        let wrong_os = $checks | update $index {|row| $row | update os ubuntu-22.04 }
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
        $env.SCRINIUM_QA_EVIDENCE = $file
        assert error {
            run-plan $last_two {|task|
                assert ($env.SCRINIUM_QA_EVIDENCE? == null)
                if $task == perf:manuscripts { error make --unspanned failed }
            }
        }
        assert equal (open --raw $file | lines) [perf:quick]
        assert error { run-plan ($last_two | last 1) {|_task| env false } }
        assert error { run-plan $last_two {|_task| null } }
        assert equal (open --raw $file | lines) [perf:quick]
        $env.SCRINIUM_QA_EVIDENCE = ($file | path join missing)
        assert error { run-plan $last_two {|_task| null } }
        hide-env SCRINIUM_QA_EVIDENCE
        run-plan ($last_two | first 1) {|task| assert equal $task perf:quick }
    } finally { rm $file }
    print 'QA scope, inventory and successful executions verified.'
}
