# Select snapshots, not just names. A local branch can differ from its namesake on origin.
def choose-branches []: nothing -> record {
    git fetch --prune origin
    let remote = git for-each-ref '--format=%(refname:strip=3) %(objectname)' refs/remotes/origin/
    | lines
    | parse "{name} {sha}"
    | where name != HEAD
    let local = git for-each-ref --sort=-HEAD '--format=%(refname:strip=2) %(objectname)' refs/heads/
    | lines
    | parse "{name} {sha}"

    let choices = $local
    | insert label {|b| $b.name }
    | append ($remote | where $it not-in $local | insert label {|b| $"origin/($b.name)" })
    | where name != main
    if ($choices | is-empty) { error make --unspanned "Create a development branch first." }
    let head = $choices | input list --fuzzy --display label "Source branch"
    if $head == null { error make --unspanned "Selection cancelled." }
    let bases = $remote | where name != $head.name
    if ($bases | is-empty) { error make --unspanned "No target branch on origin." }
    let base = $bases
    | where name == main
    | append ($bases | where name != main)
    | input list --fuzzy --display name "Base branch on origin"
    if $base == null { error make --unspanned "Selection cancelled." }
    let previous = $remote | where name == $head.name | get sha | get --optional 0
    {head: $head, base: $base, previous: $previous}
}

def draft [head: record, base: record]: nothing -> string {
    let commits = git log --no-show-signature '--format=%H%x00%cn%x00%s' $"($base.sha)..($head.sha)" --
    | lines
    | parse "{sha}\u{0}{committer}\u{0}{subject}"
    | str replace --all --regex '[[:cntrl:]]' ' ' committer subject
    if ($commits | is-empty) { error make --unspanned "No new commits for this pull request." }
    let subject = ($commits | first).subject
    let title = if ($subject | is-empty) {
        $"($head.name) -> ($base.name)"
    } else if ($commits | length) == 1 {
        $subject
    } else {
        $"[($head.name)] ($subject)"
    }
    let body = $commits | each {|c|
        let summary = $c.subject | str substring --grapheme-clusters 0..<100
        $"- ($c.sha) ($summary) \(($c.committer)\)"
    } | str join (char nl)
    $"($title | str substring --grapheme-clusters 0..<70)\n\n($body)\n"
}

# Wait for Git to unregister the checkout before removing its parent. A
# failed add may have registered the worktree before a checkout hook failed.
def remove-checkout [tree: path]: nothing -> nothing {
    let registration = $"worktree ($tree)"
    try {
        git worktree remove --force $tree
    } catch {
        let listing = git worktree list --porcelain -z | complete
        if $listing.exit_code != 0 {
            error make --unspanned $"Cannot inspect QA worktree ($tree): ($listing.stderr | str trim)"
        }
        let entries = $listing.stdout | split row (char nul)
        if $registration not-in $entries { return }

        # Retry only our own registration. Never prune other worktrees or
        # override a lock with a second --force.
        sleep 100ms
        try {
            git worktree remove --force $tree
        } catch {|err|
            error make --unspanned $"Cannot remove QA worktree ($tree): ($err.msg)"
        }
    }
}

def check-commit [sha: string, base: string]: nothing -> nothing {

    # The pinned mise lacks --at. Check a detached worktree, never the caller's files.
    let root = mktemp --directory | str trim | path expand
    let tree = $root | path join checkout
    try {
        git worktree add --quiet --detach $tree $sha
        hide-env --ignore-errors GH_TOKEN GITHUB_TOKEN
        let scope = try {
            nu --no-config-file ($tree | path join scripts ci scope.nu) local $base $sha | str trim
        } catch { 'full' }
        let task = if $scope == fast { 'qa:fast' } else { 'qa:full' }
        mise -C $tree run $task
    } finally {
        remove-checkout $tree
        rm --recursive $root
    }
}

def review [text: string]: nothing -> record {
    let edit = input "Edit in Git editor? [Y/n] " | str trim | str lowercase
    let content = if $edit in [n no] {
        $text
    } else {
        let path = mktemp --suffix .md | str trim
        try {
            $text | save --force $path
            git config edit --file $path
            open --raw $path
        } finally {
            rm --force $path
        }
    }
    let rows = $content | split row (char nl)
    let title = $rows | first | str trim
    let body = $rows | skip 1 | str join (char nl) | str trim
    if ($title | is-empty) or ($body | is-empty) {
        error make --unspanned "Empty title or body. Cancelled."
    }
    {title: $title, body: $body}
}

def verify-remote [branches: record, expected: oneof<string, nothing>]: nothing -> nothing {
    let head = $branches.head
    let base = $branches.base
    let refs = git ls-remote --refs origin $"refs/heads/($head.name)" $"refs/heads/($base.name)"
    | lines
    | parse "{sha}\trefs/heads/{name}"
    let actual = $refs | where name == $head.name | get sha | get --optional 0
    if ($refs | where name == $base.name and sha == $base.sha | is-empty) or $actual != $expected {
        error make --unspanned "Branch changed on origin. Run PR again."
    }
}

# Compare the effective destinations without printing embedded credentials.
def repository-name []: string -> string {
    str trim
    | str replace --all --regex '^(?:https?://(?:[^/]*@)?|ssh://git@|git@)github\.com[/:]|\.git$' ''
}

def check-destination []: nothing -> nothing {
    let fetch = git remote get-url origin | complete
    let push = git remote get-url --push --all origin | complete
    if $fetch.exit_code != 0 or $push.exit_code != 0 {
        error make --unspanned "Cannot determine the origin URLs."
    }
    let destinations = $push.stdout | lines
    if ($destinations | length) != 1 or ($destinations | first | repository-name) != ($fetch.stdout | repository-name) {
        error make --unspanned "Check the push destination for origin. Expected the source repository only."
    }
}

def main []: nothing -> nothing {
    try {
        let branches = choose-branches
        let head = $branches.head
        let base = $branches.base
        let push = $branches.previous != $head.sha
        let text = draft $head $base
        let repo = git config --get remote.origin.url | repository-name
        if $repo !~ '^[a-zA-Z0-9_.-]+/[a-zA-Z0-9_.-]+$' {
            error make --unspanned "Expected a GitHub origin URL."
        }
        let existing = (gh pr list --repo $repo --head $head.name --base $base.name --state open
            --json url,isCrossRepository --jq '.[] | select(.isCrossRepository == false) | .url'
            | str trim)
        if ($existing | is-not-empty) {
            error make --unspanned $"Pull request already exists: ($existing)"
        }

        print $"Checking ($head.label) at ($head.sha) -> origin/($base.name). Only committed changes are included."
        if $head.label != $head.name {
            let trust = input $"Trust ($head.label) and run its code locally? [y/N] " | str trim | str lowercase
            if $trust not-in [y yes] { error make --unspanned Cancelled. }
        }
        check-commit $head.sha $base.sha
        print $text
        let pr = review $text
        let action = if $push { "Push and create" } else { "Create" }
        let answer = input $"($action) PR ($head.name) -> ($base.name)? [y/N] " | str trim | str lowercase
        if $answer not-in [y yes] { error make --unspanned Cancelled. }

        if $push {
            if $head.name == main or (git rev-parse $"refs/heads/($head.name)" | str trim) != $head.sha {
                error make --unspanned "Cannot push main or a changed source branch."
            }
            verify-remote $branches $branches.previous
            check-destination
            git push --no-follow-tags origin $"($head.sha):refs/heads/($head.name)"
        }
        verify-remote $branches $head.sha
        let url = $pr.body | gh pr create --repo $repo --head $head.name --base $base.name --title $pr.title --body-file -
        print ($url | str trim)
    } catch {|err|
        error make --unspanned $"PR not submitted: ($err.msg)"
    }
}
