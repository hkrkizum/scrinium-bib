# Accept the two UTC schedules and the explicit diagnostic case allowlist.
export def plan [...cases: string]: record -> record {
    let request = $in
    if $request.event == schedule {
        let suite = match $request.cron {
            '17 18 * * 1,4' => 'standard'
            '17 18 * * 6' => 'weekly'
            _ => { error make --unspanned "Unknown performance schedule" }
        }
        return {suite: $suite, scenario: L03}
    }
    if $request.event != workflow_dispatch or $request.suite not-in [quick standard weekly diagnose] or $request.scenario not-in $cases {
        error make --unspanned "Unknown performance event or input"
    }
    $request | select suite scenario
}

def main []: nothing -> nothing {
    try {
        let request = {
            event: $env.GITHUB_EVENT_NAME
            cron: $env.CRON
            suite: $env.SUITE
            scenario: $env.SCENARIO
        }
        let cases = (open qa/policy.toml).ci.performance_cases
        let selected = $request | plan ...$cases
        let start = $env.SCRINIUM_CI_STARTED_UTC? | default (date now | format date %s) | into int
        $"SCRINIUM_PERF_STARTED_UTC=($start)\n" | save --raw --append $env.GITHUB_ENV
        $"suite=($selected.suite)\nscenario=($selected.scenario)\n" | save --raw --append $env.GITHUB_OUTPUT
    } catch {|err| error make --unspanned $"Cannot plan performance run: ($err.msg)" }
}
