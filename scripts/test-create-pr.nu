# Use SHA-256 like the project. Only file transport is allowed in this test.
def exercise [scenario: string, failure?: string]: nothing -> nothing {
    $env.PR_CASE = $scenario
    let run = nu --no-config-file submit.nu | complete
    if $failure == null {
        if $run.exit_code != 0 { error make --unspanned $"($scenario): ($run.stderr)" }
    } else if $run.exit_code == 0 or ($env.PR_OUTPUT | path exists) or $run.stderr !~ $failure {
        error make --unspanned $"Expected rejection for ($scenario): ($run.stderr)"
    }
}

def main []: nothing -> nothing {
    let original = $env.PWD
    let tmp = mktemp --directory | str trim
    let checkout = $tmp | path join local
    $env.PR_REMOTE = $tmp | path join origin.git
    $env.PR_OUTPUT = $tmp | path join request.json
    $env.PR_CHECK = $tmp | path join checked
    $env.GIT_CONFIG_GLOBAL = "/dev/null"
    $env.GIT_CONFIG_NOSYSTEM = "1"
    $env.GIT_ALLOW_PROTOCOL = "file"
    $env.GH_TOKEN = "offline"
    $env.MISE_STATE_DIR = $tmp | path join state
    try {
        git init --quiet --bare --object-format=sha256 --initial-branch=main $env.PR_REMOTE
        git init --quiet --object-format=sha256 --initial-branch=main $checkout
        cp scripts/create_pr.nu scripts/pr-fixture.nu $checkout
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
        '[tasks.QA-full]
run = "nu --no-config-file check.nu"' | save mise.toml
        'git rev-parse HEAD | str trim | save --force $env.PR_CHECK
if (open --raw data) != "committed" or $env.PR_CASE == fail { exit 1 }' | save check.nu
        "base" | save data
        git add .
        git commit -qm base
        git push -q origin main
        mise trust
        git switch --quiet -c topic
        exercise empty "No new commits"
        "committed" | save --force data
        git commit -qam "Add a reference"
        $env.PR_HEAD = (git rev-parse HEAD | str trim)
        "dirty" | save --force data

        exercise fail "QA-full"
        exercise cancel "Cancelled"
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
        if (open --raw $env.PR_CHECK | str trim) != $env.PR_HEAD or (open --raw data) != "dirty" {
            error make --unspanned "QA did not isolate the committed files"
        }
        if "Add a reference" not-in $posted.args or "test/repo" not-in $posted.args or $posted.body !~ $env.PR_HEAD or $posted.body !~ "Tester" {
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
        exercise untrusted "Cancelled"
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
        if (git worktree list --porcelain | lines | where $it starts-with "worktree " | length) != 1 {
            error make --unspanned "Temporary worktree not removed"
        }
        print "Offline pull request checks passed"
    } finally {
        cd $original
        rm --recursive $tmp
    }
}
