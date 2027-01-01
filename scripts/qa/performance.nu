use ../build/desktop.nu [desktop-metadata-args prepare-desktop]

# Warm only the executables and test targets used by this serial plan.
export def components [...cases: string]: nothing -> list<any> {
    let desktop = ['--manifest-path' crates/scrinium-bib/Cargo.toml '--features' library]
    let build = [build '--locked']
    let tests = [nextest run '--locked' '--no-run']
    mut groups = []
    if ($cases | any {|id| $id =~ '^[LMT]' or $id in [Q02 control] }) {
        $groups ++= [
            {
                name: 'Desktop (debug)'
                args: [...$build ...$desktop '--bin' scrinium-bib]
            }
            {
                name: 'Desktop QA (debug)'
                args: [...$build '-p' scrinium-e2e '--bin' desktop-qa]
            }
        ]
    }
    if ($cases | any {|id| $id in [Q01 S03 A01] }) {
        $groups ++= [
            {
                name: 'Reference CLI (release)'
                args: [...$build '--release' '-p' reference-cli]
            }
        ]
    }
    if Q01 in $cases {
        $groups ++= [
            {
                name: 'Citation example (debug)'
                args: [...$build ...$desktop '--example' citation_performance]
            }
        ]
    }
    if ($cases | any {|id| $id in [Q03 Q04 S02 S03] }) {
        $groups ++= [
            {
                name: 'Runtime tests'
                args: [
                    ...$tests
                    '--manifest-path'
                    crates/reference-runtime/Cargo.toml
                    '--lib'
                ]
            }
        ]
    }
    mut storage = []
    if Q02 in $cases { $storage ++= ['--lib'] }
    if S01 in $cases { $storage ++= ['--test' transfer '--test' attachments] }
    if S02 in $cases { $storage ++= ['--test' backup] }
    if ($storage | is-not-empty) {
        $groups ++= [
            {
                name: 'Storage tests'
                args: [...$tests '-p' reference-storage ...$storage]
            }
        ]
    }
    if ($groups | any {|group| 'crates/scrinium-bib/Cargo.toml' in $group.args }) {
        $groups = $groups | prepend {name: 'Desktop dependencies', args: (desktop-metadata-args)}
    }
    $groups
}

def record [row: string]: nothing -> nothing {
    if $env.GITHUB_STEP_SUMMARY? != null {
        try {
            $"($row)\n" | save --raw --append $env.GITHUB_STEP_SUMMARY
        } catch {|err|
            error make --unspanned $err.msg
        }
    }
}

# Record build cost separately from measured scenarios, including failures.
export def prepare [cases: list<any>, build: closure, --record]: nothing -> nothing {
    if $record {
        let header = "### Performance builds\n\n| Component | Elapsed (s) | Result |\n| --- | ---: | --- |"
        print $header
        record $header
    }
    for group in (components ...$cases) {
        let start = date now
        let failure = try {
            do $build $group.args
            null
        } catch {|err| $err.msg }
        if $record {
            let seconds = ((date now) - $start) | format duration sec | str replace " sec" ""
            let outcome = if $failure == null { 'OK' } else { 'Failed' }
            let row = $"| ($group.name) | ($seconds) | ($outcome) |"
            print $row
            record $row
        }
        if $failure != null { error make --unspanned $failure }
    }
}

def main [
    action: string # Suite to run, prepare, or report
    suite?: string # Suite to build for the prepare action
]: nothing -> nothing {
    try {
        cargo build --locked --quiet -p scrinium-qa --bin qa-tool
        let root = cargo metadata --locked --no-deps --format-version 1 | from json | get target_directory
        let tool = $root | path join debug qa-tool
        if $action == report {
            ^$tool report
            return
        }
        let profile = if $action == prepare { $suite } else { $action }
        let selection = $env.SCRINIUM_PERF_CASE? | default L03
        let cases = ^$tool plan $profile $selection | from json
        let build = {|args|
            if ($args | first) == metadata { prepare-desktop ...$args } else { cargo ...$args }
        }
        if $action == prepare {
            prepare $cases $build --record
            return
        }
        if $env.SCRINIUM_PERF_PREPARED? != '1' and not ($profile == quick and $env.SCRINIUM_QA_BUILT? == '1') {
            prepare $cases $build
        }
        load-env {
            SCRINIUM_PERF_TIMESTAMP: (date now | date to-timezone UTC | format date %+)
            SCRINIUM_PERF_COMMIT: (git rev-parse HEAD | str trim)
            SCRINIUM_PERF_PLATFORM: (^uname -sm | str trim | str replace " " "-")
            SCRINIUM_PERF_RUSTC: (rustc --version | str trim)
        }
        ^$tool measure $profile $selection $root $root
    } catch {|err| error make --unspanned $"Performance ($action) failed: ($err.msg)" }
}
