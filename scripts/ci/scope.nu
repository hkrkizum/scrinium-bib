# Classify repository-relative paths using the shared placement policy.
export def document-kind [path: string, policy: record]: nothing -> string {
    if $path =~ '(^|/)(?:\.{1,2}|)(?:/|$)' { return '' }
    if $path in $policy.root_files { return 'text' }
    if not ($path | str starts-with $policy.root) { return '' }
    let ext = $path | path parse | get extension
    if $ext in $policy.text_extensions { return 'text' }
    if $ext in $policy.image_extensions and ($policy.image_roots | any {|prefix| $path | str starts-with $prefix }) {
        return $ext
    }
    ''
}

# Refuse unknown statuses and incomplete name/mode pairs, including renames.
export def parse-diff [raw: string]: nothing -> list<any> {
    let items = $raw | split row (char nul)
    if ($items | last) != '' or ($items | length) mod 2 != 1 {
        error make --unspanned 'Truncated Git diff'
    }
    let format = '^:(?<old_mode>[0-7]{6}) (?<new_mode>[0-7]{6}) (?<old>[0-9a-f]{40}(?:[0-9a-f]{24})?) (?<new>[0-9a-f]{40}(?:[0-9a-f]{24})?) (?<status>[AMD])$'
    $items | drop 1 | chunks 2 | each {|pair|
        let path = $pair | last
        let header = $pair | first | parse --regex $format
        if ($header | is-empty) or $path == '' { error make --unspanned 'Invalid Git diff record' }
        $header | first | insert path $path
    }
}

def git-output [...args: string]: nothing -> record {
    let output = git ...$args | complete
    if $output.exit_code != 0 { error make --unspanned 'Git object unavailable' }
    $output
}

def git-text [...args: string]: nothing -> string {
    (git-output ...$args).stdout
}

# Compare both sides, including the deleted blob. Placement checks also run
# on the checked-out tree regardless of the scope selected here.
def valid-blob [id: string, kind: string]: nothing -> bool {
    let data = (git-output cat-file blob $id).stdout | into binary
    match $kind {
        text => {
            ($data | decode utf-8 | encode utf-8) == $data and not ($data | decode utf-8 | str contains (char nul))
        }
        png => { ($data | bytes starts-with 0x[89504e470d0a1a0a0000000d49484452]) and ($data | bytes ends-with 0x[49454e44ae426082]) }
        jpg | jpeg => { ($data | bytes starts-with 0x[ffd8ff]) and ($data | bytes ends-with 0x[ffd9]) }
        webp => { ($data | bytes starts-with 0x[52494646]) and ($data | bytes at 8..11) == 0x[57454250] }
        _ => false
    }
}

def document [change: record, policy: record]: nothing -> bool {
    let kind = document-kind $change.path $policy
    if $kind == '' { return false }
    for side in [
        {id: $change.old, mode: $change.old_mode, absent: A}
        {id: $change.new, mode: $change.new_mode, absent: D}
    ] {
        if $change.status == $side.absent {
            if $side.mode != '000000' or $side.id !~ '^0+$' { return false }
        } else if $side.mode != $policy.git_mode or not (valid-blob $side.id $kind) {
            return false
        }
    }
    true
}

# Only complete pull request or main push comparisons may select Fast.
export def select-scope [event: record]: nothing -> record {
    let full = {
        scope: full
        reason: 'Full required for this event'
        count: unknown
        base: $event.base
        target: $event.target
    }
    if $event.event != pull_request and not ($event.event == push and $event.ref == refs/heads/main) {
        return $full
    }
    let oid = '^[0-9a-f]{40}(?:[0-9a-f]{24})?$'
    if $event.base !~ $oid or $event.target !~ $oid {
        return ($full | update reason 'Invalid object ID')
    }
    try {
        for id in [$event.base $event.target] {
            if (git-text cat-file '-t' $id | str trim) != commit { error make --unspanned 'Expected a commit' }
        }
        let changes = parse-diff (
            (git-text
                diff
                '--raw'
                '-z'
                '--no-abbrev'
                '--no-renames'
                '--no-ext-diff'
                '--ignore-submodules=none'
                $event.base
                $event.target
                '--'
            )
        )
        let result = $full | update count ($changes | length)
        if ($changes | is-empty) { return ($result | update reason 'Empty diff') }
        let before = git-text cat-file blob $"($event.base):qa/policy.toml"
        let after = git-text cat-file blob $"($event.target):qa/policy.toml"
        let policy = $after | from toml
        if $before != $after or $policy.ci.default != full or not $policy.ci.enable_fast or $policy.documentation.git_mode != '100644' {
            return ($result | update reason 'Placement policy changed or Fast disabled')
        }
        if not ($changes | all {|change| document $change $policy.documentation }) {
            return ($result | update reason 'Change outside the documentation policy')
        }
        $result | merge {scope: fast reason: 'All changed files are regular documentation'}
    } catch {
        $full | update reason 'Diff or policy unavailable or invalid'
    }
}

def resolve [reference: string]: nothing -> string {
    (git-text
        rev-parse
        '--verify'
        '--end-of-options'
        $"($reference)^{commit}"
    ) | str trim
}

def summary [result: record]: nothing -> string {
    let base = if $result.base =~ '^[0-9a-f]+$' { $result.base } else { 'unknown' }
    $"Scope: ($result.scope). ($result.reason). Changes: ($result.count). Base: ($base). Target: ($result.target).\n"
}

def main [
    action: string # ci, plan or local
    ...refs: string # Comparison base and optional target, defaults to HEAD
]: nothing -> nothing {
    if ($refs | length) > 2 or ($action == ci and ($refs | is-not-empty)) {
        error make --unspanned 'Only plan and local accept a base and target'
    }
    if $action in [plan local] {
        let base = $refs.0?
        let target = $refs.1?
        let result = try {
            let commit = resolve ($target | default HEAD)
            if $base == null { error make --unspanned 'Missing comparison base' }
            let from = resolve $base
            let ancestor = if $action == local {
                git-text merge-base $from $commit | str trim
            } else {
                $from
            }
            select-scope {
                event: pull_request
                ref: local
                base: $ancestor
                target: $commit
            }
        } catch {
            {
                scope: full
                reason: 'Cannot resolve refs'
                count: unknown
                base: unknown
                target: unknown
            }
        }
        if $action == local { print $result.scope } else { print (summary $result) }
        return
    }
    if $action != ci { error make --unspanned 'Use ci, plan or local' }
    try {
        if (resolve HEAD) != $env.GITHUB_SHA { error make --unspanned 'Unexpected checkout' }
        let result = select-scope {
            event: $env.GITHUB_EVENT_NAME
            ref: $env.GITHUB_REF
            base: ($env.BASE_SHA? | default unknown)
            target: $env.GITHUB_SHA
        }
        let detail = summary $result
        print $detail
        $detail | save --raw --append $env.GITHUB_STEP_SUMMARY
        $"scope=($result.scope)\n" | save --raw --append $env.GITHUB_OUTPUT
    } catch {|err| error make --unspanned $"Unable to report scope: ($err.msg)" }
}
