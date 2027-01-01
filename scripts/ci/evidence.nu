const DIST = ['dist:linux' 'dist:windows' 'linux (22.04)' 'linux (24.04)' 'windows']

# The common runner records each completed leaf. Package and runtime jobs
# supply separate outputs so an incomplete matrix cannot look successful.
export def required [policy: record, scope: string]: nothing -> list<any> {
    if $scope not-in [fast full] { error make --unspanned 'Missing or invalid scope' }
    let checks = $policy.check
    let groups = [fast full external package]
    if ($checks | get scope | uniq | sort) != ($groups | sort) or ($checks | get id | uniq | length) != ($checks | length) {
        error make --unspanned 'Invalid check groups or duplicate IDs'
    }
    if ($checks | where scope == package | get id | sort) != ($DIST | sort) {
        error make --unspanned 'Distribution policy does not cover both platforms'
    }
    let enabled = if $scope == full { [fast full external] } else { [fast] }
    $checks | where scope in $enabled | get id | sort
}

# Used by the aggregate job and release promotion.
export def full-checks [policy: record]: nothing -> list<any> {
    required $policy full | append $DIST | sort
}

# Bind successful IDs to the entire policy, including its evidence version.
export def policy-digest [policy: record]: nothing -> string {
    $policy | to json --raw | hash sha256
}

def verify-ids [observed: list<any>, ...required: string]: nothing -> nothing {
    if ($observed | is-empty) or ($observed | sort) != $required {
        error make --unspanned $"QA check IDs differ. Expected ($required), observed ($observed)"
    }
}

def artifacts [ids: string]: nothing -> list<any> {
    if $ids !~ '^[1-9][0-9]*,[1-9][0-9]*$' {
        error make --unspanned 'Expected two artifact IDs'
    }
    let pair = $ids | split row ',' | into int
    if ($pair | uniq | length) != 2 { error make --unspanned 'Duplicate artifact IDs' }
    $pair
}

# Only a verified prior Full can skip the common and packaging runners.
export def aggregate [needs: record, context: record]: nothing -> record {
    let plan = $needs.changes.outputs
    if $needs.changes.result != success or $plan.version != $context.version {
        error make --unspanned 'Missing preflight or release version mismatch'
    }
    let expected = required $context.policy $plan.scope
    # GitHub can omit the output entirely when the release step is skipped.
    let reuse = $plan.source? != null and $plan.source != ''
    let dispatch = $context.event == workflow_dispatch
    let tag = $context.event == push and ($context.ref | str starts-with 'refs/tags/v')
    let fast = $plan.scope == fast
    if $fast and ($context.policy.ci.default != full or $context.policy.ci.enable_fast? != true) {
        error make --unspanned 'Fast is disabled or the placement policy is invalid'
    }
    if $fast and $context.event != pull_request and not ($context.event == push and $context.ref == refs/heads/main) {
        error make --unspanned 'Fast is unavailable for this event'
    }
    if $reuse and ($fast or (not $tag and not ($dispatch and $context.release_test == reuse)) or $plan.source !~ '^[1-9][0-9]*$') {
        error make --unspanned 'Reuse is limited to verified tags and manual tests'
    }
    if $dispatch and $context.release_test == reuse and not $reuse {
        error make --unspanned 'Dry run required verified main artifacts'
    }
    for job in [checks package linux windows] {
        let expected_state = if $reuse or ($fast and $job != checks) { 'skipped' } else { 'success' }
        let job_result = $needs | get --optional $job
        let state = $job_result.result? | default missing
        if $state != $expected_state {
            error make --unspanned $"($job): expected ($expected_state), got ($state)"
        }
    }
    if $reuse {
        return {
            scope: reused
            run: $plan.source
            artifacts: (artifacts $plan.ids)
        }
    }
    let ids = try {
        $needs.checks.outputs.ids | from json
    } catch {
        error make --unspanned 'Missing completed checks'
    }
    verify-ids $ids ...$expected
    if $fast {
        return {
            scope: fast
            checks: $expected
            artifacts: []
        }
    }
    let linux = $needs.linux.outputs
    let windows = $needs.windows.outputs
    if $linux.jammy != '22.04' or $linux.noble != '24.04' or $windows.startup != success or $windows.installer != success {
        error make --unspanned 'Missing distribution runtime verification'
    }
    let packages = $needs.package.outputs
    {
        scope: full
        schema: $context.policy.ci.evidence_version
        policy: (policy-digest $context.policy)
        run: $context.run
        attempt: $context.attempt
        repo: $context.repo
        sha: $context.sha
        checks: ($ids | append $DIST | sort)
        artifacts: (artifacts $"($packages.linux),($packages.windows)")
    }
}

def timing [observed: list<any>, ...needed: string]: nothing -> string {
    let cpu = try {
        open --raw /proc/cpuinfo | lines | where $it starts-with 'model name' | first | str replace --regex '^.*?:\s*' ''
    } catch {
        'unknown'
    }
    let start = $env.SCRINIUM_QA_STARTED_UTC | into int
    let preparation = $start - ($env.SCRINIUM_CI_STARTED_UTC | into int)
    let elapsed = (date now | format date '%s' | into int) - $start
    let missing = $needed | where {|id| $id not-in $observed }
    [
        '### Common checks'
        $"Commit: ($env.GITHUB_SHA). CPU: ($cpu)"
        $"Preparation: ($preparation) s. Checks: ($elapsed) s."
        $"Recorded: ($observed | length)/($needed | length). Missing: ($missing | length) ($missing | str join ', ')"
        ''
    ] | str join (char nl)
}

def summarize [result: record]: nothing -> string {
    let url = $"($env.GITHUB_SERVER_URL)/($env.GITHUB_REPOSITORY)/actions/runs/($env.GITHUB_RUN_ID)"
    let header = $"### QA complete - ($url)\nCommit: ($env.GITHUB_SHA)\n"
    if $result.scope == reused {
        let source = $"($env.GITHUB_SERVER_URL)/($env.GITHUB_REPOSITORY)/actions/runs/($result.run)"
        return $"($header)Reused previous Full: ($source)\n"
    }
    let state = if $result.scope == fast { 'Fast passed. Distribution unverified.' } else { 'Full passed on all platforms.' }
    $"($header)($state) Checks: ($result.checks | length)\n\n($result.checks | str join ', ')\n"
}

def main [action: string]: nothing -> nothing {
    try {
        let policy = open qa/policy.toml
        if $action == start {
            let path = $env.RUNNER_TEMP | path join checked-ids.txt
            "" | save --raw $path
            $"SCRINIUM_QA_EVIDENCE=($path)\nSCRINIUM_QA_STARTED_UTC=(date now | format date '%s')\n" | save --raw --append $env.GITHUB_ENV
            return
        }
        if $action == checks {
            let ids = open --raw $env.SCRINIUM_QA_EVIDENCE | lines
            let expected = required $policy $env.SCOPE
            timing $ids ...$expected | save --raw --append $env.GITHUB_STEP_SUMMARY
            verify-ids $ids ...$expected
            $"ids=($ids | to json --raw)\n" | save --raw --append $env.GITHUB_OUTPUT
            return
        }
        if $action != complete { error make --unspanned 'Use start, checks or complete' }
        let result = aggregate ($env.NEEDS | from json) {
            event: $env.GITHUB_EVENT_NAME
            ref: $env.GITHUB_REF
            release_test: $env.RELEASE_TEST
            version: (open Cargo.toml).workspace.package.version
            repo: $env.GITHUB_REPOSITORY
            sha: $env.GITHUB_SHA
            run: $env.GITHUB_RUN_ID
            attempt: $env.GITHUB_RUN_ATTEMPT
            policy: $policy
        }
        if $result.scope == full {
            $result | to json --raw | save --raw ($env.RUNNER_TEMP | path join qa-evidence.json)
        }
        summarize $result | save --raw --append $env.GITHUB_STEP_SUMMARY
        $"scope=($result.scope)\nids=($result.artifacts | str join ',')\n" | save --raw --append $env.GITHUB_OUTPUT
    } catch {|err| error make --unspanned $"QA evidence failed: ($err.msg)" }
}
