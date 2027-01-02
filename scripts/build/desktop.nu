use build.nu metadata-args

# Local QA executes native binaries. An explicit target, even the host one,
# adds a directory below Cargo's target_directory.
export def host-output []: nothing -> string {
    let root = try {
        cargo metadata --locked --no-deps --format-version 1 | from json | get target_directory
    } catch {|err| error make $err.raw }
    let target = $env.CARGO_BUILD_TARGET?
    if $target == null { return $root }
    if $target != (rustc --print host-tuple | str trim) {
        error make --unspanned $"Local QA requires a native CARGO_BUILD_TARGET, got ($target)"
    }
    $root | path join $target
}

# The offline notice generator needs the same target graph as the release
# build, including dependencies of workspace members not being compiled.
export def desktop-metadata-args []: nothing -> list<string> {
    let target = $env.CARGO_BUILD_TARGET? | default { rustc --print host-tuple | str trim }
    [
        metadata
        '--locked'
        '--format-version'
        '1'
        ...(metadata-args $target --library)
    ]
}

# Performance passes the arguments already selected for its build plan.
export def prepare-desktop [...args: string]: nothing -> nothing {
    let command = $args | default --empty { desktop-metadata-args }
    let result = cargo ...$command | complete
    if $result.exit_code != 0 {
        error make --unspanned $"Cannot resolve desktop dependencies: ($result.stderr)"
    }
}

def main []: nothing -> nothing {
    prepare-desktop
}
