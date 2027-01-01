# Use SHA-256 like the project. Only file transport is allowed in this test.
def exercise [scenario: string, failure?: string]: nothing -> nothing {
    $env.PR_CASE = $scenario
    try {
        let before = git worktree list --porcelain | lines | where $it starts-with "worktree "
        let run = nu --no-config-file submit.nu | complete
        if $scenario == locked {
            # Only the fixture may release the lock it created during QA.
            let tree = open --raw $env.PR_LOCKED
            if not ($tree | path exists) { error make --unspanned "Deleted a locked checkout" }
            git worktree unlock $tree
            git worktree remove --force $tree
        }
        let after = git worktree list --porcelain | lines | where $it starts-with "worktree "
        if $after != $before {
            error make --unspanned $"Temporary worktree not removed: ($after | str join ', '). ($run.stderr)"
        }
        if $failure == null {
            if $run.exit_code != 0 { error make --unspanned $run.stderr }
        } else if $run.exit_code == 0 or ($env.PR_OUTPUT | path exists) or $run.stderr !~ $failure {
            error make --unspanned $"Expected rejection: ($run.stderr)"
        }
    } catch {|err|
        error make --unspanned $"($scenario): ($err.msg)"
    }
}

def main []: nothing -> nothing {
    hide-env --ignore-errors GIT_INDEX_FILE GIT_DIR GIT_WORK_TREE GITHUB_TOKEN SCRINIUM_QA_EVIDENCE GITHUB_ACTIONS
    let original = $env.PWD
    let tmp = mktemp --directory | str trim
    let checkout = $tmp | path join local
    load-env {
        TMPDIR: $tmp
        PR_REMOTE: ($tmp | path join origin.git)
        PR_RETRY: ($tmp | path join retry)
        PR_LOCKED: ($tmp | path join locked)
        PR_OUTPUT: ($tmp | path join request.json)
        PR_CHECK: ($tmp | path join checked)
        GIT_CONFIG_GLOBAL: /dev/null
        GIT_CONFIG_NOSYSTEM: "1"
        GIT_ALLOW_PROTOCOL: file
        GH_TOKEN: offline
        MISE_STATE_DIR: ($tmp | path join state)
    }
    try {
        git init --quiet --bare --object-format=sha256 --initial-branch=main $env.PR_REMOTE
        git init --quiet --object-format=sha256 --initial-branch=main $checkout
        mkdir ($checkout | path join scripts ci) ($checkout | path join qa)
        cp scripts/ci/scope.nu ($checkout | path join scripts ci)
        open qa/policy.toml | update ci.enable_fast true | to toml | save ($checkout | path join qa policy.toml)
        cp scripts/dev/create_pr.nu tests/dev/pr-fixture.nu $checkout
        cd $checkout
        # Source both files in a fresh shell so prompts and gh stay mocked.
        "source pr-fixture.nu\nsource create_pr.nu" | save submit.nu
        git config user.name Tester
        git config user.email test@example.org
        $env.GIT_EDITOR = "nu --no-config-file editor.nu"
        'def main [path: path] {
            let content = if $env.PR_CASE == blank { "" } else { "Edited title\n\nReviewed body" }
            $content | save --force $path
        }' | save editor.nu
        let url = "https://github.com/test/repo.git"
        git config $"url.($env.PR_REMOTE).insteadOf" $url
        git remote add origin $url
        '[tasks."qa:fast"]
run = "nu --no-config-file check.nu fast"
[tasks."qa:full"]
run = "nu --no-config-file check.nu full"' | save mise.toml
        'def main [scope: string] {
if $env.PR_CASE == docs {
    if $scope != fast { error make --unspanned "Expected Fast" }
    exit 1
}
if $scope != full { error make --unspanned "Expected Full" }
git rev-parse HEAD | str trim | save --force $env.PR_CHECK
if $env.PR_CASE == locked {
    git worktree lock $env.PWD
    $env.PWD | save $env.PR_LOCKED
}
if (open --raw data) != "committed" or $env.PR_CASE == fail { exit 1 }
}' | save check.nu
        "base" | save data
        git add .
        git commit -qm base
        git push -q origin main
        mise trust
        git switch --quiet -c topic
        exercise empty "No new commits"
        "Manual" | save README.md
        git add README.md
        git commit -qm "Only a document"
        exercise docs "qa:fast"
        if (git ls-remote origin refs/heads/topic | is-not-empty) { error make --unspanned "Pushed after failed Fast" }
        git switch -q main
        git switch -q -C topic
        "committed" | save --force data
        git commit -qam "Add a reference"
        $env.PR_HEAD = (git rev-parse HEAD | str trim)
        "dirty" | save --force data

        exercise retry Cancelled
        if not ($env.PR_RETRY | path exists) { error make --unspanned "Missing worktree removal retry" }
        exercise locked "Cannot remove QA worktree"

        # A failed post-checkout hook leaves a registered Git worktree.
        let hook = ".git/hooks/post-checkout"
        mkdir .git/hooks
        "#!/usr/bin/env -S nu --no-config-file\nprint --stderr 'Checkout rejected'\nexit 1" | save $hook
        chmod +x $hook
        exercise checkout "Checkout rejected"
        rm $hook

        exercise fail "qa:full"
        exercise cancel Cancelled
        exercise blank "Empty title or body"
        exercise duplicate "already exists"
        if (git ls-remote origin refs/heads/topic | is-not-empty) {
            error make --unspanned "Pushed before confirmation"
        }
        let other = $tmp | path join other.git
        git init --quiet --bare --object-format=sha256 $other
        git remote set-url --push origin $other
        exercise redirect "push destination"
        if (git ls-remote $other | is-not-empty) { error make --unspanned "Pushed to another repository" }
        git config --unset remote.origin.pushurl
        exercise submit
        let posted = open $env.PR_OUTPUT
        if (open --raw $env.PR_CHECK | str trim) != $env.PR_HEAD or (open --raw data) != dirty {
            error make --unspanned "QA did not isolate the committed files"
        }
        if "Add a reference" not-in $posted.args or "test/repo" not-in $posted.args or $posted.body !~ $env.PR_HEAD or $posted.body !~ Tester {
            error make --unspanned "Unexpected pull request draft"
        }
        rm $env.PR_OUTPUT

        exercise edit
        let edited = open $env.PR_OUTPUT
        if "Edited title" not-in $edited.args or $edited.body != "Reviewed body" {
            error make --unspanned "Editor changes not submitted"
        }
        rm $env.PR_OUTPUT

        git commit --allow-empty -qm "Local only"
        rm $env.PR_CHECK
        exercise untrusted Cancelled
        if ($env.PR_CHECK | path exists) { error make --unspanned "Ran untrusted QA" }
        exercise remote
        if (open --raw $env.PR_CHECK | str trim) != $env.PR_HEAD {
            error make --unspanned "Did not use the selected remote snapshot"
        }
        rm $env.PR_OUTPUT
        exercise race "Branch changed on origin"
        if (git --git-dir $env.PR_REMOTE rev-parse topic | str trim) != $env.PR_HEAD {
            error make --unspanned "Unexpected update to origin/topic"
        }
        print "Offline pull request checks passed"
    } finally {
        cd $original
        rm --recursive $tmp
    }
}
