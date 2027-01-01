use std/assert
use ../../scripts/ci/evidence.nu [aggregate required]
def verify-cli [needs: record, ...ids: string]: nothing -> nothing {
    let tmp = mktemp --directory | str trim
    try {
        let version = (open Cargo.toml).workspace.package.version
        load-env {
            SCOPE: full
            SCRINIUM_QA_EVIDENCE: ($tmp | path join successful)
            GITHUB_RUN_ID: '31'
            GITHUB_RUN_ATTEMPT: '2'
            GITHUB_OUTPUT: ($tmp | path join out)
            GITHUB_ENV: ($tmp | path join env)
            SCRINIUM_CI_STARTED_UTC: (date now | format date %s)
            GITHUB_SERVER_URL: 'https://github.com'
            GITHUB_STEP_SUMMARY: ($tmp | path join summary)
            GITHUB_REPOSITORY: hkrkizum/scrinium-bib
            GITHUB_REF: refs/heads/main
            GITHUB_SHA: ('' | fill --character a --width 64)
            GITHUB_EVENT_NAME: push
            NEEDS: ($needs | update changes.outputs.version $version | to json --raw)
            RELEASE_TEST: ''
            RUNNER_TEMP: $tmp
        }
        let script = 'scripts/ci/evidence.nu'
        nu --no-config-file $script start
        load-env (
            open --raw $env.GITHUB_ENV
            | lines
            | parse "{name}={value}"
            | transpose --header-row --as-record
        )
        assert (($env.SCRINIUM_QA_EVIDENCE | path type) == file)
        assert ((nu --no-config-file $script checks | complete).exit_code != 0)
        assert ("Missing" in (open --raw $env.GITHUB_STEP_SUMMARY))
        $ids | str join (char nl) | save --raw --force $env.SCRINIUM_QA_EVIDENCE
        nu --no-config-file $script checks
        nu --no-config-file $script complete
        let receipt = open ($tmp | path join qa-evidence.json)
        assert equal $receipt.scope full
        assert equal $receipt.policy (open qa/policy.toml | to json --raw | hash sha256)
        assert equal $receipt.artifacts [42 43]
        assert ("CPU" in (open --raw $env.GITHUB_STEP_SUMMARY))
        assert ("Preparation" in (open --raw $env.GITHUB_STEP_SUMMARY))
        assert ('Full passed' in (open --raw $env.GITHUB_STEP_SUMMARY))
        assert ('ids=42,43' in (open --raw $env.GITHUB_OUTPUT))
    } finally {
        rm --recursive $tmp
    }
}

def fixture [scope: string, ...checks: string]: nothing -> record {
    let full = $scope == full
    let state = if $full { 'success' } else { 'skipped' }
    {
        changes: {
            result: success
            outputs: {
                scope: $scope
                version: 1.2.3
                source: ''
                ids: ''
            }
        }
        checks: {
            result: success
            outputs: {
                ids: ($checks | to json --raw)
            }
        }
        package: {
            result: $state
            outputs: (if $full { {linux: '42', windows: '43'} } else { {} })
        }
        linux: {
            result: $state
            outputs: (if $full { {jammy: '22.04', noble: '24.04'} } else { {} })
        }
        windows: {
            result: $state
            outputs: (if $full { {startup: success, installer: success} } else { {} })
        }
    }
}

def verify-fast [context: record, fast: record]: nothing -> nothing {
    for disabled in [false 'true' 1 null] {
        let invalid = $context | update policy.ci.enable_fast $disabled
        assert error { aggregate $fast $invalid }
    }
    assert error { aggregate $fast ($context | reject policy.ci.enable_fast) }
    assert error { aggregate $fast ($context | update policy.ci.default fast) }
    assert equal (aggregate $fast $context).scope fast
    assert equal (aggregate ($fast | reject changes.outputs.source) $context).scope fast
    assert error { aggregate ($fast | reject checks) $context }
    assert equal (aggregate $fast ($context | update event pull_request)).scope fast
    for event in [merge_group workflow_dispatch] {
        assert error { aggregate $fast ($context | update event $event) }
    }
}

def main []: nothing -> nothing {
    let policy = try {
        open qa/policy.toml
    } catch {|err| error make --unspanned $"Cannot load evidence policy: ($err.msg)" }
    let context = {
        event: push
        ref: refs/heads/main
        release_test: ''
        version: 1.2.3
        repo: hkrkizum/scrinium-bib
        sha: ('' | fill --character a --width 64)
        run: '31'
        attempt: '2'
        policy: ($policy | upsert ci.enable_fast true)
    }
    let fast_ids = required $context.policy fast
    let all_ids = required $context.policy full
    assert ($fast_ids | all {|id| $id in $all_ids })
    assert (($all_ids | length) > ($fast_ids | length))
    let fast = fixture fast ...$fast_ids
    let full = fixture full ...$all_ids
    verify-fast $context $fast
    assert error { aggregate ($full | reject windows.result) $context }
    let receipt = aggregate $full $context
    assert equal $receipt.scope full
    assert equal $receipt.artifacts [42 43]
    assert equal ($receipt.checks | sort) (
        $all_ids
        | append [dist:linux dist:windows 'linux (22.04)' 'linux (24.04)' windows]
        | sort
    )
    for needs in [$fast $full] {
        for check in [changes checks] {
            for state in [failure skipped cancelled timed_out ''] {
                assert error { aggregate ($needs | update $check {result: $state outputs: {}}) $context }
            }
        }
        for ids in [
            []
            ($fast_ids | drop 1)
            ($all_ids | append $fast_ids)
        ] {
            assert error { aggregate ($needs | update checks.outputs.ids ($ids | to json --raw)) $context }
        }
        assert error { aggregate ($needs | update changes.outputs.scope '') $context }
        assert error { aggregate ($needs | update changes.outputs.version '') $context }
    }
    for job in [package linux windows] {
        assert error { aggregate ($fast | update $job {result: success outputs: {}}) $context }
        for state in [failure skipped cancelled timed_out] {
            assert error { aggregate ($full | update $job {result: $state outputs: {}}) $context }
        }
        let fixture = $full | get --optional $job
        assert ($fixture != null)
        for key in ($fixture.outputs | columns) {
            let missing = $full | update $job {result: success outputs: ($fixture.outputs | reject $key)}
            assert error { aggregate $missing $context }
        }
    }
    assert error { aggregate ($full | update package.outputs.windows '42') $context }
    assert error { aggregate ($full | update linux.outputs.noble '22.04') $context }
    assert error { aggregate ($full | update windows.outputs.startup skipped) $context }
    assert error { aggregate $full ($context | update policy.check []) }
    let duplicate = $context.policy.check | append ($context.policy.check | first)
    assert error { aggregate $full ($context | update policy.check $duplicate) }
    let reuse = $fast | update changes.outputs {scope: full version: 1.2.3 source: '22' ids: '42,43'} | update checks {result: skipped outputs: {}}
    assert error { aggregate $reuse $context }
    let tag = $context | update ref refs/tags/v1.2.3
    assert equal (aggregate $reuse $tag).scope reused
    assert error { aggregate ($reuse | update changes.outputs.source 22) $tag }
    assert error { aggregate ($reuse | update changes.outputs.ids '') $tag }
    let manual = $context | merge {event: workflow_dispatch release_test: reuse}
    assert equal (aggregate $reuse $manual).scope reused
    assert error { aggregate $reuse ($manual | update release_test fallback) }
    assert error { aggregate $full $manual }
    verify-cli $full ...$all_ids
    print "Required QA checks and matrix evidence verified"
}
