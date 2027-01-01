# Desktop and runtime have dedicated bylaw configurations. Verify all other
# packages under their actual Cargo workspace, including command line tools.
export def workspaces []: nothing -> list<any> {
    let root = try { open Cargo.toml } catch {|err| error make $err.raw }
    let names = $root.workspace.members | path basename
    let standalone = glob crates/*/Cargo.toml | sort | each {|path|
        let name = $path | path dirname | path basename
        if $name not-in [scrinium-bib reference-runtime] and $name not-in $names {
            {manifest: $path, packages: [$name]}
        }
    }
    [
        {
            manifest: ('Cargo.toml' | path expand)
            packages: $names
        }
        ...$standalone
    ]
}

# cargo-bylaw v0.1.1 does not export an edge list. Informational violations
# include the evidence needed for module-level cycle and permission checks.
export def bylaw-config [group: record]: nothing -> record {
    mut selectors = {}
    mut rules: list<any> = [
        {
            id: workspace-cycles
            kind: no-cycles
            within: $group.packages
            grouping: crates
            scope: actual
        }
    ]
    for name in $group.packages {
        let binaries = glob $"crates/($name)/src/bin/*.rs" | sort | each {|path| $path | path parse | get stem }
        let modules = [$name ...$binaries] | each {|target| $"($target | str replace -a '-' '_')::**" }
        $selectors = $selectors | insert $name {modules: $modules}
        $rules ++= [
            {
                id: $"($name)-edges"
                kind: forbid-dependencies
                from: $name
                to: $name
                scope: actual
                severity: info
            }
        ]
    }
    {
        version: 1
        analysis: {
            manifest_path: $group.manifest
            packages: $group.packages
            target_kinds: [library binary]
            incomplete: deny
        }
        selectors: $selectors
        rule: $rules
    }
}

export def analyze [group: record, check: closure]: nothing -> string {
    let tmp = mktemp --directory | str trim
    try {
        let config = $tmp | path join bylaw.toml
        bylaw-config $group | to toml | save --raw $config
        let result = do $check $config
        if $result.exit_code != 0 {
            let detail = $result.stdout | str substring 0..<4096
            error make --unspanned $"Bylaw failed: ($result.stderr) ($detail)"
        }
        $result.stdout
    } finally {
        rm --recursive $tmp
    }
}

def bylaw []: nothing -> nothing {
    if $env.SCRINIUM_PROFILE? != desktop {
        exec ./scripts/dev.nu desktop -c nu --no-config-file scripts/qa/architecture.nu bylaw
    }
    try {
        cargo nextest run --locked --manifest-path crates/scrinium-bib/Cargo.toml --no-default-features --lib --test architecture
        for group in (workspaces) {
            print $"cargo-bylaw: ($group.manifest)"
            analyze $group {|path|
                cargo bylaw check --config $path --format json | complete
            } | cargo run --quiet --locked -p scrinium-qa --bin qa-tool -- bylaw ...$group.packages
        }
        cargo bylaw check --config bylaw.toml
        cargo bylaw check --config bylaw-runtime.toml
        cargo bylaw check --config bylaw-desktop.toml
    } catch {|err| error make $err.raw }
}

def fast []: nothing -> nothing {
    nu --no-config-file tests/quality/test_architecture.nu
    let listing = git ls-files -z --cached --others --exclude-standard -- '*.rs' '*Cargo.toml' | complete
    if $listing.exit_code != 0 { error make --unspanned $listing.stderr }
    $listing.stdout | cargo run --quiet --locked -p scrinium-qa --bin qa-tool -- architecture
    let crates = glob crates/*/Cargo.toml | sort | path dirname
    for directory in [
        (pwd)
        ...$crates
    ] {
        print $"Mille: ($directory)"
        try {
            cd $directory
            mille check --fail-on warning
        } catch {|err| error make $err.raw }
    }
}

def main [mode: string]: nothing -> nothing {
    try {
        match $mode {
            fast => { fast }
            bylaw => { bylaw }
            _ => { error make --unspanned "Expected fast or bylaw" }
        }
    } catch {|err|
        error make --unspanned $"Architecture check failed: ($err.msg)"
    }
}
