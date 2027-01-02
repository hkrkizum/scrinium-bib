# Create a separate history or extend one of our own reports. A concurrent
# update must fail the ordinary fast-forward push, never overwrite its tip.
def main [
    site: path # Artifact downloaded from the successful measurement job
]: nothing -> nothing {
    let tmp = mktemp --directory
    try {
        let prefix = 'docs(coverage):'
        let sha = git rev-parse HEAD | str trim
        let report = open ($site | path join report.json)
        if $report.sha != $sha { error make --unspanned 'Wrong coverage revision' }
        let tip = git ls-remote --heads origin refs/heads/main | split row (char tab) | first
        if $tip != $sha { error make --unspanned 'Stale main revision' }
        $env.GIT_INDEX_FILE = $tmp | path join index
        let existing = git ls-remote --heads origin refs/heads/coverage | str trim
        let parents = if $existing == '' {
            git read-tree --empty
            []
        } else {
            git fetch --quiet --no-tags --depth=1 origin refs/heads/coverage
            let parent = git rev-parse FETCH_HEAD | str trim
            let subject = git show --no-patch --format=%s $parent
            if not ($subject | str starts-with $prefix) {
                error make --unspanned 'Unrecognized coverage branch'
            }
            git read-tree $parent
            ['-p' $parent]
        }
        for name in [coverage.svg report.json summary.md] {
            let file = $site | path join $name
            if ($file | path type) != file { error make --unspanned $"Missing artifact: ($name)" }
            let blob = git hash-object -w -- $file | str trim
            git update-index --add --cacheinfo $"100644,($blob),($name)"
        }
        let tree = git write-tree | str trim
        let message = $"($prefix) Linux Rust lines for ($sha)"
        let commit = git -c 'user.name=github-actions[bot]' -c 'user.email=41898282+github-actions[bot]@users.noreply.github.com' commit-tree $tree ...$parents -m $message | str trim
        git push origin $"($commit):refs/heads/coverage"
    } finally {
        rm --recursive $tmp
    }
}
