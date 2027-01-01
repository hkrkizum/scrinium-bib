use std/assert
use ../../scripts/ci/evidence.nu [full-checks policy-digest]
use ../../scripts/ci/release.nu [
    validate-tag
    eligible
    complete
    choose
    verify-files
    verify-archive
]

const REPO = 'hkrkizum/scrinium-bib'
# Never complete a missing pair using an artifact from an earlier attempt.
def incomplete-pairs [data: record]: nothing -> nothing {
    let fetch = {|path|
        if $path =~ /workflows/ {
            {
                workflow_runs: [
                    $data.run
                    ($data.run | update id 32)
                ]
            }
        } else if $path =~ '/jobs\?' {
            {jobs: $data.jobs}
        } else if $path =~ /runs/31/ {
            {
                artifacts: ($data.assets | where id != 43)
            }
        } else {
            let second = $data.assets | where id != 42 | each {|asset| $asset | update workflow_run.id 32 }
            {artifacts: $second}
        }
    }
    assert equal (choose $data.context {api: $fetch proof: {|_id| $data.proof }}) {}
}

def fixture []: nothing -> record {
    let sha = '' | fill --character f --width 64
    let repository = {full_name: $REPO, id: 7}
    let run = {
        id: 31
        run_attempt: 2
        repository: $repository
        head_repository: $repository
        head_sha: $sha
        path: .github/workflows/build.yml
        event: push
        head_branch: main
        status: completed
        conclusion: success
    }
    let source = {
        id: 31
        head_sha: $sha
        head_branch: main
        repository_id: 7
        head_repository_id: 7
    }
    let assets = [scrinium-bib-linux-x64 scrinium-bib-windows-x64 qa-evidence-2] | enumerate | each {|a|
        {
            id: (42 + $a.index) name: $a.item expired: false size_in_bytes: 100
            digest: ('sha256:' + ('' | fill --character a --width 64)) workflow_run: $source
        }
    }
    let jobs = [
        changes
        checks
        'package (linux)'
        'package (windows)'
        'linux (22.04)'
        'linux (24.04)'
        windows
        'QA complete'
    ] | each {|name| {name: $name conclusion: success} }
    let policy = try {
        open qa/policy.toml
    } catch {|err| error make --unspanned $"Cannot load release policy: ($err.msg)" }
    let proof = {
        scope: full
        schema: $policy.ci.evidence_version
        policy: ($policy | policy-digest)
        run: '31'
        attempt: '2'
        sha: $sha
        repo: $REPO
        checks: (full-checks $policy)
        artifacts: [42 43]
    }
    {
        context: {
            repo: $REPO
            sha: $sha
            mode: release
            policy: $policy
        }
        run: $run
        jobs: $jobs
        assets: $assets
        proof: $proof
    }
}

def select-fixture [data: record]: nothing -> record {
    let fetch = {|path|
        if $path =~ '/workflows/build.yml/runs\?' {
            {
                workflow_runs: ($data.runs? | default [$data.run])
            }
        } else if $path =~ '/runs/[0-9]+/jobs\?' {
            {jobs: $data.jobs}
        } else if $path =~ '/runs/[0-9]+/artifacts\?' {
            {artifacts: $data.assets}
        } else {
            error make --unspanned $"Unexpected request: ($path)"
        }
    }
    choose $data.context {api: $fetch proof: {|_id| $data.proof }}
}

def test-files []: nothing -> nothing {
    let original = $env.PWD
    let tmp = mktemp --directory | str trim
    try {
        cd $tmp
        assert error { verify-files $tmp }
        let expected = [
            scrinium-bib-x86_64-unknown-linux-gnu.tar.gz
            scrinium-bib-x86_64-pc-windows-gnu.zip
            scrinium-bib-x86_64-pc-windows-gnu-setup.exe
        ]
        for file in $expected {
            0x[00ff1122] | save $file
            let hash = open --raw $file | hash sha256
            $"($hash)  ($file)\n" | save --raw $"($file).sha256"
        }
        let paths = verify-files $tmp
        assert equal ($paths | length) 6
        # cargo-dist appends an empty line to the binary-mode checksum of
        # each archive. The installer uses the single-line text form above.
        for file in ($expected | first 2) {
            let hash = open --raw $file | hash sha256
            let sidecar = $"($file).sha256"
            let line = $"($hash) *($file)"
            for invalid in [
                $"($line)\n($line)\n"
                $"($line)\n \n"
                $"($line)\n\n\n"
                $"($hash) *../($file)\n\n"
            ] {
                $invalid | save --raw --force $sidecar
                assert error { verify-files $tmp }
            }
            $"($line)\n" | save --raw --force $sidecar
            assert equal (verify-files $tmp) $paths
            $"($line)\n\n" | save --raw --force $sidecar
            assert equal (verify-files $tmp) $paths
        }
        for file in $expected {
            'tampered' | save --force $file
            assert error { verify-files $tmp }
            0x[00ff1122] | save --force $file
        }
        let asset = $expected | first
        let digest = 'sha256:' + (open --raw $asset | hash sha256)
        verify-archive $asset $digest
        assert error { verify-archive $asset sha256:000 }
        '' | save --force $asset
        let empty_hash = open --raw $asset | hash sha256
        $"($empty_hash)  ($asset)\n" | save --raw --force $"($asset).sha256"
        assert error { verify-files $tmp }
    } finally {
        cd $original
        rm --recursive $tmp
    }
}

def main []: nothing -> nothing {
    let data = fixture
    incomplete-pairs $data
    assert equal (select-fixture ($data | update assets [])) {}
    let tag = {tag: v1.2.3-rc.1, version: 1.2.3-rc.1, sha: $data.context.sha}
    validate-tag $tag {base: $tag.sha commit: $tag.sha}
    assert error { validate-tag ($tag | update tag v1.2.3) {base: $tag.sha commit: $tag.sha} }
    assert error { validate-tag $tag {base: other commit: $tag.sha} }
    assert error { validate-tag $tag {base: $tag.sha commit: other} }
    assert (eligible $data.run $data.context)
    for change in [
        {event: workflow_dispatch}
        {event: pull_request}
        {head_branch: feature}
        {head_sha: other}
        {status: in_progress}
        {conclusion: failure}
        {path: .github/workflows/other.yml}
        {
            repository: {full_name: other/repo}
        }
        {
            head_repository: {full_name: other/repo}
        }
    ] {
        assert not (eligible ($data.run | merge $change) $data.context)
    }
    assert not (complete [])
    assert (complete ($data.jobs | append {name: publish conclusion: skipped}))
    for job in $data.jobs {
        let rest = $data.jobs | where name != $job.name
        assert not (complete $rest)
        assert not (complete ($rest | append ($job | update conclusion skipped)))
        assert not (complete ($data.jobs | append $job))
    }
    for mode in [release reuse] {
        assert equal (select-fixture ($data | update context.mode $mode)) {source: '31' ids: '42,43'}
    }
    assert equal (select-fixture ($data | update context.mode fallback)) {}
    assert equal (select-fixture ($data | insert runs [])) {}
    assert error { select-fixture ($data | insert runs [] | update context.mode reuse) }
    for replacement in [
        {scope: fast}
        {schema: 0}
        {
            checks: []
        }
        {
            checks: ($data.proof.checks | drop 1)
        }
        {
            checks: ($data.proof.checks | append ($data.proof.checks | first))
        }
    ] {
        assert equal (select-fixture ($data | update proof ($data.proof | merge $replacement))) {}
    }
    for key in [
        repo
        sha
        run
        attempt
        policy
        artifacts
    ] {
        assert error { select-fixture ($data | update proof ($data.proof | update $key tampered)) }
    }
    for asset in $data.assets {
        let others = $data.assets | where id != $asset.id
        assert equal (select-fixture ($data | update assets $others)) {}
        for value in [null 'false' 0] {
            let malformed = $others | append ($asset | update expired $value)
            assert equal (select-fixture ($data | update assets $malformed)) {}
        }
        assert equal (
            select-fixture (
                $data
                | update assets ($others | append ($asset | update expired true))
            )
        ) {}
        assert error { select-fixture ($data | update assets ($data.assets | append $asset)) }
        for invalid in [
            {digest: ''}
            {size_in_bytes: 0}
            {
                workflow_run: ($asset.workflow_run | update head_sha other)
            }
            {
                workflow_run: ($asset.workflow_run | update id 32)
            }
            {
                workflow_run: ($asset.workflow_run | update repository_id 8)
            }
            {
                workflow_run: ($asset.workflow_run | update head_repository_id 8)
            }
        ] {
            let bad = $others | append ($asset | merge $invalid)
            assert error { select-fixture ($data | update assets $bad) }
        }
    }
    test-files
    print "Release provenance and integrity checks passed"
}
