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

# Bind every receipt to the command actually executed. External preparation is
# explicit because invoking the user-facing task alone would skip input checks.
def validate-binding [row: record, tasks: record]: nothing -> nothing {
    let task = match $row.id {
        'test:quarto' => 'external:quarto'
        'library:verify-model' => 'external:verify-model'
        _ => $row.id
    }
    let os = match $row.id {
        'linux (22.04)' => 'ubuntu-22.04'
        'linux (24.04)' => 'ubuntu-24.04'
        windows => 'windows'
        _ => 'linux'
    }
    if $row.task != $task or $row.os != $os {
        error make --unspanned $"Wrong command or platform for ($row.id)"
    }
    let package = $os != linux or $task in [dist:linux dist:windows]
    let external = $task in [external:quarto external:verify-model]
    if ($row.scope == package) != $package or ($row.scope == external) != $external {
        error make --unspanned $"Wrong CI scope for ($row.id)"
    }
    if $os != linux { return }
    let binding = $tasks | get --optional $task
    if ($binding.run? | is-empty) and ($row.id != format or ($binding.depends? | is-empty)) {
        error make --unspanned $"Missing implementation for ($row.id)"
    }
    if $task == lint:actions and $binding.run != actionlint {
        error make --unspanned "Expected actionlint to check the workflows"
    }
    if $external {
        let mode = if $task == external:quarto { 'quarto' } else { 'rten' }
        if $binding.run != $"nu --no-config-file scripts/qa/external.nu ($mode)" {
            error make --unspanned $"Missing preparation for ($row.id)"
        }
    }
}

# Reject policies that can skip or misidentify a required task.
export def validate [policy: record, tasks: record]: nothing -> nothing {
    let rows = $policy.check
    if $policy.ci.default != full or ($rows | length) != ($rows.id | uniq | length) or ($rows | length) != ($rows.task | uniq | length) {
        error make --unspanned 'Invalid QA default or duplicate checks'
    }
    for row in $rows {
        if $row.status != active or $row.scope not-in [fast full external package] {
            error make --unspanned $"Invalid check ($row.id)"
        }
        validate-binding $row $tasks
    }
    let must = [
        format
        qa:docs
        qa:repository
        lint:ci
        clippy:core
        lint:actions
        lint:dist
        lint:nix
        lint:nu
        lint:python
        lint:rust-policy
        lint:toml
        lint:yaml
        qa:automation:rust
    ]
    let fast = schedule $policy fast
    if not ($must | all {|id| $id in $fast.id }) { error make --unspanned 'Incomplete Fast' }
    for task in $policy.performance.separate {
        if $task in $rows.id or $tasks not-has $task { error make --unspanned $"Incorrect performance scope ($task)" }
    }
}

def save-evidence [file: path, receipt: record]: nothing -> nothing {
    let summary = $env.GITHUB_STEP_SUMMARY?
    try {
        $"($receipt.id)\n" | save --raw --append $file
        if $summary != null {
            $"- ($receipt.id) ($receipt.seconds)s\n" | save --raw --append $summary
        }
    } catch {|err| error make --unspanned $"Cannot record ($receipt.id): ($err.msg)" }
}

def ensure-pending [file: path, id: string]: nothing -> nothing {
    let completed = try {
        open --raw $file | lines
    } catch {|err|
        error make $err.raw
    }
    if $id in $completed { error make --unspanned $"Duplicate check: ($id)" }
}

# Record each ID once, only after its task has exited successfully.
export def run-plan [checks: table, execute: closure]: nothing -> nothing {
    let evidence = $env.SCRINIUM_QA_EVIDENCE?
    hide-env --ignore-errors SCRINIUM_QA_EVIDENCE
    for row in $checks {
        try {
            if $evidence != null { ensure-pending $evidence $row.id }
            let start = date now
            print $"QA start ($row.id)"
            do $execute $row.task
            let elapsed = ((date now) - $start) | format duration sec | str replace " sec" ""
            print $"QA passed ($row.id) in ($elapsed)s"
            if $evidence != null { save-evidence $evidence {id: $row.id, seconds: $elapsed} }
        } catch {|err| error make --unspanned $"Check ($row.id) failed: ($err.msg)" }
    }
}

def main [
    scope: string # Check group or plan
    ...refs: string # Optional base and target for plan
]: nothing -> nothing {
    try {
        if ($refs | length) > 2 or ($scope != plan and ($refs | is-not-empty)) {
            error make --unspanned 'Only plan accepts an optional base and target'
        }
        let policy = open qa/policy.toml
        validate $policy (open mise.toml).tasks
        if $scope == plan {
            print "Fast is included in local Full. CI Full also requires external and package."
            print ($policy.check | select scope group id os | to tsv)
            print "External: qa/external.toml (Quarto, RTen model and tokenizer). Local Full: desktop shell, Japanese fonts, Xvfb and Pandoc."
            print $"Separate measurements: ($policy.performance.separate | str join ', ')"
            if ($refs | is-not-empty) { nu --no-config-file scripts/ci/scope.nu plan ...$refs }
            return
        }
        if $scope == full { $env.SCRINIUM_QA_BUILT = "1" }
        run-plan (schedule $policy $scope) {|task| mise run -j 1 $task }
        if $scope == full { print "Local Full passed. CI also requires qa:external, both distributions and platform checks." }
    } catch {|err| error make --unspanned $"QA failed: ($err.msg)" }
}
