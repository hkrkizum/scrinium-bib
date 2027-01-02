use evidence.nu [full-checks policy-digest]

const REPO = 'hkrkizum/scrinium-bib'

const JOBS = [
    changes
    checks
    'package (linux)'
    'package (windows)'
    'linux (22.04)'
    'linux (24.04)'
    windows
    'QA complete'
]

const FILENAMES = [
    scrinium-bib-x86_64-unknown-linux-gnu.tar.gz
    scrinium-bib-x86_64-pc-windows-gnu.zip
    scrinium-bib-x86_64-pc-windows-gnu-setup.exe
]

# Check both annotated and lightweight tags against the current main history.
export def validate-tag [release: record, resolved: record]: nothing -> nothing {
    if $release.tag != $"v($release.version)" or $release.version !~ '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$' {
        error make --unspanned 'Tag does not match the workspace version'
    }
    if $resolved.base != $release.sha or $resolved.commit != $release.sha {
        error make --unspanned 'Tag moved or commit is outside main history'
    }
}

# Workflow list responses can include unrelated or in-progress runs.
export def eligible [run: record, context: record]: nothing -> bool {
    (
        $run.repository.full_name == $context.repo and
        $run.head_repository?.full_name? == $context.repo and
        $run.repository.id == $run.head_repository.id and
        $run.event == push and
        $run.path == .github/workflows/build.yml and
        $run.head_branch == main and
        $run.head_sha == $context.sha and
        $run.status == completed and
        $run.conclusion == success
    )
}

# The latest attempt must have exactly one successful job per environment.
export def complete [jobs: table]: nothing -> bool {
    let selected = $jobs | where name in $JOBS
    ($selected | get name | sort) == ($JOBS | sort) and ($selected | all {|job| $job.conclusion == success })
}

def assets [run: record, artifacts: table]: nothing -> list<any> {
    let names = [
        scrinium-bib-linux-x64
        scrinium-bib-windows-x64
        $"qa-evidence-($run.run_attempt)"
    ]
    let valid = $artifacts | where name in $names and ($it.expired | describe) == bool and not $it.expired
    for asset in $valid {
        let source = $asset.workflow_run
        if (
            $source.id != $run.id or $source.head_sha != $run.head_sha or $source.head_branch != main or
            $source.repository_id != $run.repository.id or $source.head_repository_id != $run.repository.id or
            $asset.size_in_bytes <= 0 or $asset.id <= 0 or $asset.digest !~ '^sha256:[0-9a-f]{64}$'
        ) {
            error make --unspanned $"Invalid provenance or digest for ($asset.name)"
        }
    }
    if ($valid | uniq-by name | length) != ($valid | length) or ($valid | uniq-by id | length) != ($valid | length) {
        error make --unspanned 'Ambiguous distribution artifacts'
    }
    if ($valid | length) != 3 { return [] }
    $names | each {|name| $valid | where name == $name | first }
}

# Resolve the complete set within a single run. Missing evidence forces Full;
# contradictory provenance or a corrupt checksum aborts promotion.
export def choose [context: record, client: record]: nothing -> record {
    if $context.mode == fallback { return {} }
    let query = $"branch=main&event=push&head_sha=($context.sha)&status=success&per_page=100"
    let endpoint = $"repos/($context.repo)/actions"
    let runs = do $client.api $"($endpoint)/workflows/build.yml/runs?($query)"
    for run in $runs.workflow_runs {
        if not (eligible $run $context) { continue }
        let base = $"($endpoint)/runs/($run.id)"
        let jobs = do $client.api $"($base)/jobs?per_page=100"
        if not (complete $jobs.jobs) { continue }
        let listing = do $client.api $"($base)/artifacts?per_page=100"
        let selected = assets $run $listing.artifacts
        if ($selected | is-empty) { continue }
        let ids = $selected | first 2 | get id
        let proof = do $client.proof ($selected | last)
        if $proof.scope? != full or $proof.schema? != $context.policy.ci.evidence_version or $proof.checks? != (full-checks $context.policy) { continue }
        if (
            $proof.sha != $context.sha or $proof.repo != $context.repo or $proof.run != ($run.id | into string) or
            $proof.attempt != ($run.run_attempt | into string) or $proof.policy != ($context.policy | policy-digest) or
            $proof.artifacts != $ids
        ) {
            error make --unspanned 'Full evidence does not match the selected artifacts'
        }
        return {
            source: ($run.id | into string)
            ids: ($ids | str join ',')
        }
    }
    if $context.mode == reuse { error make --unspanned 'Dry run requires a matching Full build from main' }
    {}
}

# Verify the evidence archive before parsing the one named JSON member.
export def verify-archive [path: path, digest: string]: nothing -> nothing {
    let actual = try {
        open --raw $path | hash sha256
    } catch {
        error make --unspanned 'Cannot read evidence archive'
    }
    if $digest != $"sha256:($actual)" { error make --unspanned 'Invalid Full evidence digest' }
}

def download-proof [id: int, archive: path]: nothing -> nothing {
    let endpoint = $"repos/($REPO)/actions/artifacts/($id)/zip"
    try {
        gh api $endpoint out> $archive
    } catch {|err| error make --unspanned $"Cannot download QA evidence ($id): ($err.msg)" }
}

def proof [asset: record]: nothing -> record {
    let temp = mktemp --directory | str trim
    let archive = $temp | path join evidence.zip
    try {
        download-proof $asset.id $archive
        verify-archive $archive $asset.digest
        unzip -p $archive qa-evidence.json | from json
    } finally {
        rm --recursive $temp
    }
}

# Return only the six exact release paths. Do not accept path traversal,
# empty payloads, extra checksum lines or mismatched filenames.
export def verify-files [dir: path]: nothing -> list<any> {
    mut paths = []
    for name in $FILENAMES {
        let path = $dir | path join $name
        let sidecar = $"($path).sha256"
        if ($path | path type) != file or ($sidecar | path type) != file {
            error make --unspanned $"Missing or empty release file: ($name)"
        }
        let result = try {
            {
                size: (ls $path | first | get size)
                hash: (open --raw $path | hash sha256)
                lines: (open --raw $sidecar | lines)
            }
        } catch {
            error make --unspanned $"Cannot read ($name) and its checksum"
        }
        if $result.size == 0b { error make --unspanned $"Empty release file: ($name)" }
        if $result.lines not-in [
            [$"($result.hash)  ($name)"]
            [$"($result.hash) *($name)"]
            # cargo-dist ends its binary-mode record with two newlines.
            [$"($result.hash) *($name)" ""]
        ] {
            error make --unspanned $"Release checksum mismatch for ($name)"
        }
        $paths ++= [$path $sidecar]
    }
    $paths
}

def api [path: string]: nothing -> record {
    try {
        gh api $path | from json
    } catch {|err| error make --unspanned $"GitHub API failed: ($err.msg)" }
}

def check-tag [context: record]: nothing -> nothing {
    let base = api $"repos/($REPO)/compare/($context.sha)...main"
    let current = api $"repos/($REPO)/commits/($env.GITHUB_REF)"
    validate-tag $context {base: $base.merge_base_commit.sha, commit: $current.sha}
}

def main [
    action: string # plan, verify or publish
]: nothing -> nothing {
    try {
        if $env.GITHUB_REPOSITORY != $REPO { error make --unspanned 'Expected the original release repository' }
        let tag = $env.GITHUB_EVENT_NAME == push and ($env.GITHUB_REF | str starts-with refs/tags/v)
        let mode = if $tag {
            'release'
        } else {
            $env.RELEASE_TEST?
        }
        if not $tag and ($env.GITHUB_EVENT_NAME != workflow_dispatch or $mode not-in [reuse fallback]) {
            error make --unspanned 'Expected a release tag or manual release test'
        }
        let context = {
            repo: $REPO
            sha: $env.GITHUB_SHA
            mode: $mode
            policy: (open qa/policy.toml)
            tag: $env.GITHUB_REF_NAME
            version: (open Cargo.toml).workspace.package.version
        }
        if $action == plan {
            if $tag { check-tag $context }
            let source = choose $context {
                api: {|url| api $url }
                proof: {|asset| proof $asset }
            }
            let summary = if ($source | is-empty) {
                $"Rebuilding ($context.sha) with Full verification."
            } else {
                $"source=($source.source)\nids=($source.ids)\n" | save --raw --append $env.GITHUB_OUTPUT
                $"Reusing Full artifacts ($source.ids) for ($context.sha) from https://github.com/($REPO)/actions/runs/($source.source)"
            }
            print $summary
            $"($summary)\n" | save --raw --append $env.GITHUB_STEP_SUMMARY
            return
        }
        let files = verify-files release-files
        if $action == verify {
            print "Verified all release checksums"
            return
        }
        if $action != publish or not $tag { error make --unspanned 'Publication requires a tag push' }
        check-tag $context
        let flags = if '-' in $context.tag { ['--prerelease'] } else { [] }
        gh release create $context.tag --repo $REPO --verify-tag --generate-notes ...$flags ...$files
    } catch {|err| error make --unspanned $"Release verification failed: ($err.msg)" }
}
