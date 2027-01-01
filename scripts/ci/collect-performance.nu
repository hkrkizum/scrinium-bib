# Fetch the exact public run and its log into an isolated directory.
export def retrieve [id: int, gh: closure]: nothing -> nothing {
    if $id <= 0 { error make --unspanned 'Expected a positive run ID' }
    let repo = 'hkrkizum/scrinium-bib'
    try {
        do $gh [api $"repos/($repo)/actions/runs/($id)"] | save --raw $"($id).json"
        let metadata = open $"($id).json"
        if $metadata.id != $id or ($metadata.run_attempt | describe) != int or $metadata.run_attempt <= 0 {
            error make --unspanned 'Expected matching run ID and attempt'
        }
        do $gh [
            run
            view
            ($id | into string)
            '--repo'
            $repo
            '--attempt'
            ($metadata.run_attempt | into string)
            '--log'
        ] | save --raw $"($id).log"
    } catch {|err| error make --unspanned $"Failed to collect run ($id): ($err.msg)" }
}

# Print a candidate only. Reviewed baselines are never updated automatically.
def main [
    --progress # Group eligible and missing samples by CPU without emitting thresholds.
    --cpu: string # Restrict the output to this exact CPU model.
    ...runs: int # Distinct successful public main runs.
]: nothing -> nothing {
    if ($runs | is-empty) or ($runs | uniq | length) != ($runs | length) {
        error make --unspanned 'Expected distinct public main Performance run IDs'
    }
    let tmp = mktemp --directory | str trim
    let cwd = $env.PWD
    try {
        cd $tmp
        for id in $runs {
            retrieve $id {|args| gh ...$args }
        }
        cd $cwd
        let mode = if $progress { 'progress' } else { 'candidate' }
        let selected = $cpu | default ''
        cargo run --quiet --locked -p scrinium-qa --bin qa-tool -- collect $tmp $mode $selected ...$runs
    } finally {
        cd $cwd
        rm --recursive $tmp
    }
}
