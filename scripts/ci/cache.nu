# Every CARGO* variable is part of the dependency cache key.
export def cargo-env [profile: string]: nothing -> record {
    let jobs = match $profile {
        desktop => '2'
        cross => '4'
        _ => { error make --unspanned "Unsupported build profile" }
    }
    {CARGO_BUILD_JOBS: $jobs, CARGO_INCREMENTAL: '0', CARGO_TERM_COLOR: always}
}

# Inspect compiler outputs only, without following symlinks into other caches.
export def compiled []: nothing -> bool {
    glob '{target,crates/*-compare/target}/**/*.{rlib,rmeta}' --no-dir --no-symlink | is-not-empty
}

# All setup runners are Linux. Boot time cannot jump when UTC synchronizes.
def clock []: nothing -> float {
    try {
        open --raw /proc/uptime | parse '{elapsed} {_}' | first | get elapsed | into float
    } catch {|err| error make --unspanned $"Cannot read runner clock: ($err.msg)" }
}

def seconds [start: string, stop: string]: nothing -> string {
    if $start == '' or $stop == '' or ($stop | into float) < ($start | into float) { return '-' }
    (($stop | into float) - ($start | into float)) | into string --decimals 1
}

# Prefix restores and exact hits are separate observations.
export def report [values: record, end: float]: nothing -> string {
    let nix = if $values.NIX_RESULT != success {
        $values.NIX_RESULT
    } else if $values.NIX_RESTORED != '' {
        'Hit'
    } else {
        match $values.NIX_LOOKUP {
            'true' => 'Lookup hit only'
            'false' => 'Miss'
            _ => 'Unknown'
        }
    }
    let cargo = if $values.RESTORE_RESULT != success {
        $values.RESTORE_RESULT
    } else {
        match $values.RESTORE_EXACT {
            'true' => 'Exact hit'
            'false' => 'Exact miss'
            _ => 'Unknown'
        }
    }
    let files = match $values.RESTORE_RESULT {
        success if $values.CLEAN != 'true' => 'Already present or not inspected'
        success if (compiled) => 'Compiled dependencies restored'
        success => 'No compiled dependencies observed'
        _ => '-'
    }
    let nix_time = seconds $values.START $values.RESTORE_START
    let cargo_time = seconds $values.RESTORE_START ($end | into string)
    [
        '### Dependency cache'
        ''
        '| Restore action | Key | Elapsed (s) | Cargo target files |'
        '| --- | --- | ---: | --- |'
        $'| Nix | ($nix) | ($nix_time) | - |'
        $'| Cargo | ($cargo) | ($cargo_time) | ($files) |'
        ''
        'An exact miss can restore a previous dependency set. See the setup log for the matched key.'
        'Durations include metadata and shell setup within each action, excluding post-job saves.'
        ''
    ] | str join (char nl)
}

def main [
    stage: string # start, cargo or report
]: nothing -> nothing {
    try {
        match $stage {
            report => {
                let result = report $env (clock)
                print $result
                $result | save --raw --append $env.GITHUB_STEP_SUMMARY
                return
            }
            start => {
                cargo-env $env.PROFILE | items {|key, value| $"($key)=($value)\n" } | str join | save --raw --append $env.GITHUB_ENV
            }
            cargo => {
                let clean = not (compiled)
                $"clean=($clean)\n" | save --raw --append $env.GITHUB_OUTPUT
            }
            _ => { error make --unspanned "Use start, cargo or report" }
        }
        $"start=(clock)\n" | save --raw --append $env.GITHUB_OUTPUT
    } catch {|err| error make --unspanned $"Cache ($stage) failed: ($err.msg)" }
}
