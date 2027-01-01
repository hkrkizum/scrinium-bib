use std/assert

def step [job: record, id: string]: nothing -> record {
    let matching = $job.steps | where id? == $id
    assert equal ($matching | length) 1 $"Expected exactly one step: ($id)"
    $matching | first
}

def command [job: record, id: string]: nothing -> string {
    step $job $id | get run
}

def verify-common [build: record]: nothing -> nothing {
    let jobs = $build.jobs
    assert equal $build.permissions {contents: read}
    assert equal $build.on.push.branches [main]
    assert equal $build.on.push.tags ['v*']
    assert ('pull_request' in $build.on and 'merge_group' in $build.on)
    assert equal $build.on.workflow_dispatch.inputs.release_test.options [none reuse fallback]
    assert ('last_commit' not-in $build.on.workflow_dispatch.inputs)
    assert equal $jobs.changes.permissions {contents: read actions: read}
    assert equal ($jobs.changes.steps | first).with.fetch-depth 0
    assert ('release_version.nu check' in (command $jobs.changes version))
    assert ('scope.nu ci' in (command $jobs.changes diff))
    assert ('release.nu plan' in (command $jobs.changes release))
    let refs = (step $jobs.changes diff).env.BASE_SHA
    assert ('github.event.pull_request.base.sha || github.event.before' in $refs)
    let checks = $jobs.checks
    assert equal $checks.if "needs.changes.outputs.source == ''"
    let setup = $checks.steps | where uses? == ./.github/actions/setup | first
    assert equal $setup.with {profile: desktop lane: desktop}
    assert ('if' not-in $setup)
    assert ('mise run -j 1 qa:fast' in (command $checks fast))
    assert ('mise run -j 1 qa:full' in (command $checks full))
    assert ('mise run qa:external' in (command $checks external))
    assert ('evidence.nu checks' in (command $checks evidence))
    assert (
        $checks.steps
        | any {|step| 'run' in $step and 'scripts/ci/evidence.nu start' in $step.run }
    )
    let cache = step $checks external-cache
    assert equal $cache.with.path target/qa-external
    assert ("qa/external.toml" in $cache.with.key)
    for id in [fast full external] {
        let step = step $checks $id
        let scope = if $id == fast { 'fast' } else { 'full' }
        assert equal $step.if $"env.SCOPE == '($scope)'"
    }
}

def verify-distribution [jobs: record]: nothing -> nothing {
    assert equal $jobs.package.strategy.fail-fast false
    assert equal $jobs.package.strategy.matrix.platform [linux windows]
    assert equal $jobs.linux.strategy.fail-fast false
    assert equal $jobs.linux.strategy.matrix.ubuntu ['22.04' '24.04']
    assert ('mise run "dist:$PLATFORM"' in (command $jobs.package dist))
    assert ('GITHUB_OUTPUT' in (command $jobs.linux runtime))
    assert ('GITHUB_OUTPUT' in (command $jobs.windows startup))
    assert ('GITHUB_OUTPUT' in (command $jobs.windows installer))
    let helpers = step $jobs.package qa-helper
    assert equal $helpers.with.name 'distribution-qa-${{ matrix.platform }}'
    assert equal $helpers.with.path 'target/distribution-qa/*'
    assert ('tests/distribution/helper.nu' in (command $jobs.package helper))
    for platform in [
        {os: windows, job: $jobs.windows}
        {os: linux, job: $jobs.linux}
    ] {
        let helper = step $platform.job qa-helper
        assert equal $helper.with.name $"distribution-qa-($platform.os)"
        assert equal $helper.with.path target/distribution-qa
        assert equal $helper.with.digest-mismatch error
    }
    let linux = command $jobs.linux runtime
    assert (
        'xvfb-run' in $linux and 'desktop-qa distribution linux "$stem/scrinium-bib"' in $linux
    )
    let startup = command $jobs.windows startup
    assert ('desktop-qa.exe distribution bundle package' in $startup)
    assert ('desktop-qa.exe distribution windows package/scrinium-bib.exe' in $startup)
    assert (
        'desktop-qa.exe distribution installer "$setup" package' in (command $jobs.windows installer)
    )
    let archive = step $jobs.package archive
    assert equal ($archive.with.path | lines) [
        'target/distrib/*-setup.exe'
        'target/distrib/*.zip'
        'target/distrib/*.tar.gz'
        'target/distrib/*.sha256'
    ]
}

def verify-publication [jobs: record]: nothing -> nothing {
    let gate = $jobs.complete
    assert equal $gate.name 'QA complete'
    assert equal $gate.needs [changes checks package linux windows]
    assert ('always()' in $gate.if)
    assert ('evidence.nu complete' in (command $gate verify))
    assert equal $jobs.release-test.permissions {actions: read contents: read}
    assert equal $jobs.publish.permissions {actions: read contents: write}
    assert ("github.event_name == 'push'" in $jobs.publish.if)
    assert ("startsWith(github.ref, 'refs/tags/v')" in $jobs.publish.if)
    assert ("github.event_name == 'workflow_dispatch'" in $jobs.release-test.if)
    for job in [$jobs.publish $jobs.release-test] {
        assert equal $job.needs [changes complete]
        assert ("needs.complete.result == 'success'" in $job.if)
        let download = (step $job download).with
        assert equal $download.digest-mismatch error
        assert equal $download.artifact-ids '${{ needs.complete.outputs.ids }}'
        assert equal $download.run-id '${{ needs.changes.outputs.source || github.run_id }}'
    }
}

def verify [build: record]: nothing -> nothing {
    verify-common $build
    verify-distribution $build.jobs
    verify-publication $build.jobs
}

def main []: nothing -> nothing {
    try {
        let text = open --raw .github/workflows/build.yml
        assert (
            $text !~ 'continue-on-error|pull_request_target|paths-ignore|secrets\.|self-hosted|last_commit'
        )
        assert ($text !~ '(?m)^ +(?:CARGO|CC|CXX|CFLAGS|CMAKE|RUST)\w*:')
        assert (
            $text =~ '(?s)uses: ./.github/actions/nu.+release_version.nu check.+scope.nu ci.+release.nu plan'
        )
        assert (
            $text =~ '(?s)inputs.compare_e2e.+SCRINIUM_E2E_JOBS: "1".+mise run qa:e2e'
        )
        assert equal ($text | split row 'mise run -j 1 qa:fast' | length) 2
        assert equal ($text | split row 'mise run -j 1 qa:full' | length) 2
        let build = $text | from yaml
        verify $build
        let repeated = $build.jobs.linux.steps | append (step $build.jobs.linux runtime)
        assert error { verify ($build | update jobs.linux.steps $repeated) }
        assert error { verify ($text | str replace 'evidence.nu start' 'evidenceXnu start' | from yaml) }
        assert error { verify ($build | update jobs.windows.steps ($build.jobs.windows.steps | where id? != qa-helper)) }
        assert error { verify ($build | update jobs.linux.strategy.matrix.ubuntu ['22.04']) }
        assert error { verify ($build | update jobs.checks.steps ($build.jobs.checks.steps | where id? != external)) }
        assert error { verify ($build | update jobs.complete.needs [checks package linux windows]) }
    } catch {|err| error make --unspanned $"Build workflow regression: ($err.msg)" }
    print "Build routing and publication guards verified"
}
