# Resolve each responsibility once. Only the outer runner may write evidence.
export def schedule [policy: record, scope: string]: nothing -> table {
    let rows = $policy.check
    let selected = match $scope {
        fast => {
            $rows | where scope == fast
        }
        full => {
            $rows | where scope in [fast full]
        }
        external => {
            $rows | where scope == external
        }
        test | audit | e2e | automation => {
            $rows | where group == $scope
        }
        _ => { error make --unspanned $"Unknown QA scope ($scope)" }
    }
    if ($selected | is-empty) { error make --unspanned $"Empty scope ($scope)" }
    $selected
}

export def validate [policy: record, tasks: record]: nothing -> nothing {
    let rows = $policy.check
    if $policy.ci.default != full or ($rows | length) != ($rows.id | uniq | length) or ($rows | length) != ($rows.task | uniq | length) {
        error make --unspanned 'Invalid QA default or duplicate checks'
    }
    for row in $rows {
        if $row.status != active or $row.scope not-in [fast full external package] or $row.os not-in [linux windows ubuntu-22.04 ubuntu-24.04] {
            error make --unspanned $"Invalid check ($row.id)"
        }
        if $row.scope == package and $row.group == package { continue }
        let task = $tasks | get $row.task
        if ($task.run? | is-empty) and ($row.id != format or ($task.depends? | is-empty)) { error make --unspanned $"Missing implementation for ($row.id)" }
    }
    let must = [
        format
        'qa:docs'
        'qa:repository'
        'lint:ci'
        'clippy:core'
        'lint:rust-policy'
    ]
    let fast = schedule $policy fast
    if not ($must | all {|id| $id in $fast.id }) { error make --unspanned 'Incomplete Fast' }
    for task in $policy.performance.separate {
        if $task in $rows.id or $task not-in ($tasks | columns) { error make --unspanned $"Incorrect performance scope ($task)" }
    }
}

export def run-plan [checks: table, evidence, execute: closure]: nothing -> nothing {
    for row in $checks {
        if $evidence != null and $row.id in (open --raw $evidence | lines) { error make --unspanned $"Duplicate check: ($row.id)" }
        let start = date now
        print $"QA start ($row.id)"
        do $execute $row.task
        let elapsed = ((date now) - $start) / 1sec | into string --decimals 2
        print $"QA passed ($row.id) in ($elapsed)s"
        if $evidence != null {
            $"($row.id)\n" | save --raw --append $evidence
            if $env.GITHUB_STEP_SUMMARY? != null {
                $"- ($row.id) ($elapsed)s\n" | save --raw --append $env.GITHUB_STEP_SUMMARY
            }
        }
    }
}

def main [scope: string, base?: string, target?: string]: nothing -> nothing {
    try {
        let policy = open qa/policy.toml
        validate $policy (open mise.toml).tasks
        if $scope == plan {
            print "Fast is included in local Full. CI Full also requires external and package."
            print ($policy.check | select scope group id os | to tsv)
            print "External: qa/external.toml (Quarto, RTen model and tokenizer). Local Full: desktop shell, Japanese fonts, Xvfb and Pandoc."
            print $"Separate measurements: ($policy.performance.separate | str join ', ')"
            if $base != null { nu --no-config-file scripts/ci/scope.nu plan $base ($target | default HEAD) }
            return
        }
        let evidence = $env.SCRINIUM_QA_EVIDENCE?
        hide-env --ignore-errors SCRINIUM_QA_EVIDENCE
        if $scope == full { $env.SCRINIUM_QA_BUILT = "1" }
        (run-plan
            (schedule $policy $scope)
            $evidence
            {|task| mise run -j 1 $task }
        )
        if $scope == full { print "Local Full passed. CI also requires qa:external, both distributions and platform checks." }
    } catch {|err| error make --unspanned $"QA failed: ($err.msg)" }
}
