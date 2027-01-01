# Exercise a transient cleanup failure without touching another worktree.
export def --wrapped "git worktree remove" [...args]: nothing -> string {
    try {
        if $env.PR_CASE == retry and not ($env.PR_RETRY | path exists) {
            "retry" | save $env.PR_RETRY
            ^git worktree remove --force ($env.PR_REMOTE | path join absent)
        } else {
            ^git worktree remove ...$args
        }
    } catch {|err|
        error make --unspanned $"Worktree fixture failed: ($err.msg)"
    }
}

# Run the real Git and mise commands, intercepting the prompts and GitHub.
export def --wrapped "input list" [...args]: table -> record {
    let options = $in
    if ($args | last) == "Source branch" {
        if "main" in $options.name { error make --unspanned "Main offered as source" }
        if $env.PR_CASE in [remote untrusted] { return ($options | where label == origin/topic | first) }
        return ($options | first)
    }
    $options | first
}

# Simulate confirmation, editor and race conditions.
export def input [question: string]: nothing -> string {
    if $env.PR_CASE == untrusted and ($question | str starts-with Trust) { return n }
    if ($question | str starts-with Edit) {
        if $env.PR_CASE in [edit blank] { return y }
        return n
    }
    if $env.PR_CASE in [cancel retry] { return n }
    if $env.PR_CASE == race {
        git --git-dir $env.PR_REMOTE update-ref refs/heads/main $env.PR_HEAD
    }
    "y"
}

# Capture the exact title, body and branch arguments without network access.
export def --wrapped gh [...args]: oneof<string, nothing> -> string {
    let body = $in
    if ($args | take 2) == [pr list] {
        if $env.PR_CASE == duplicate { return https://github.com/test/repo/pull/42 }
        return ""
    }
    if ($args | take 2) != [pr create] { error make --unspanned "Unexpected GitHub command" }
    try {
        {args: $args, body: $body} | to json | save $env.PR_OUTPUT
    } catch {|err|
        error make --unspanned $err.msg
    }
    "https://github.com/test/repo/pull/1"
}
