use std/assert
use ../../scripts/ci/performance.nu plan

def main []: nothing -> nothing {
    let tmp = mktemp --directory | str trim
    try {
        let perf = open .github/workflows/performance.yml
        let job = $perf.jobs.performance
        let text = open --raw .github/workflows/performance.yml
        assert ("scripts/qa/performance.nu prepare" in $text)
        assert ("scripts/qa/performance.nu report" in $text)
        assert ("tests/performance/run.py" not-in $text)
        assert equal $perf.permissions {contents: read}
        assert equal $perf.concurrency.cancel-in-progress false
        assert equal $job.runs-on ubuntu-24.04
        assert (
            $text !~ 'pull_request_target|upload-artifact|secrets\.|self-hosted|: write|actions/cache'
        )
        assert ("github.repository == 'hkrkizum/scrinium-bib'" in $job.if)
        assert ("github.event.repository.visibility == 'public'" in $job.if)
        assert ("github.ref_type == 'branch'" in $job.if)
        assert (
            $text =~ '(?s)persist-credentials: false.+uses: ./.github/actions/setup.+profile: desktop\s+lane: desktop.+save-cache: .false..+performance.nu'
        )
        assert ($text !~ '(?m)^ +(?:CARGO|CC|CXX|CFLAGS|CMAKE|RUST)\w*:')
        let manual = $perf.on.workflow_dispatch.inputs
        let cases = (open qa/policy.toml).ci.performance_cases
        assert equal $manual.scenario.options $cases
        assert equal $cases [L01 L02 L03 M01 M02]
        assert equal $manual.suite.options [quick standard weekly diagnose]
        assert equal $perf.on.schedule.cron ['17 18 * * 1,4' '17 18 * * 6']
        let schedule = {
            event: schedule
            cron: '17 18 * * 1,4'
            suite: ''
            scenario: ''
        }
        assert equal (plan $schedule ...$cases) {suite: standard scenario: L03}
        assert equal (plan ($schedule | update cron '17 18 * * 6') ...$cases) {suite: weekly scenario: L03}
        let dispatch = {
            event: workflow_dispatch
            cron: ''
            suite: quick
            scenario: M02
        }
        for suite in $manual.suite.options {
            assert equal (plan ($dispatch | update suite $suite) ...$cases) {suite: $suite scenario: M02}
        }
        for event in [
            ($schedule | update cron 'bad')
            ($dispatch | update suite unknown)
            ($dispatch | update scenario L05)
            ($dispatch | update event push)
        ] { assert error { plan $event ...$cases } }
        load-env {
            GITHUB_EVENT_NAME: workflow_dispatch CRON: '' SUITE: diagnose SCENARIO: L02
            GITHUB_ENV: ($tmp | path join env) GITHUB_OUTPUT: ($tmp | path join out)
        }
        nu --no-config-file scripts/ci/performance.nu
        assert equal (open --raw $env.GITHUB_OUTPUT | lines) ['suite=diagnose' 'scenario=L02']
        assert ((open --raw $env.GITHUB_ENV) =~ '^SCRINIUM_PERF_STARTED_UTC=[0-9]+\n$')
    } finally {
        rm --recursive $tmp
    }
    print "Performance workflow checks passed"
}
