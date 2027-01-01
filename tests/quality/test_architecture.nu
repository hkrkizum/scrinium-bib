use ../read.nu [read-config]
use std/assert
use ../../scripts/qa/architecture.nu [workspaces bylaw-config analyze]

def policy [cfg: record, expected: record]: nothing -> nothing {
    let rows = $cfg.check | where id == $expected.id
    assert equal ($rows | length) 1
    let check = $rows | first
    assert equal $check.scope $expected.scope
    assert equal $check.status active
}

def scopes []: nothing -> nothing {
    let groups = workspaces
    let expected = glob crates/*/Cargo.toml
    | path dirname
    | path basename
    | sort
    assert equal ($groups.packages | flatten | sort) $expected
    assert equal ($groups | length) 4
    assert equal ($groups | first).packages ((read-config Cargo.toml).workspace.members | path basename)
    assert equal (
        $groups
        | skip 1
        | get packages
        | flatten
        | sort
    ) [docx-compare inference-compare pdf-compare]
    for group in $groups {
        let config = try {
            bylaw-config $group | to toml | from toml
        } catch {|err|
            error make $err.raw
        }
        assert equal $config.analysis.incomplete deny
        assert equal $config.analysis.target_kinds [library binary]
        assert equal $config.analysis.packages $group.packages
        let workspace = $config.rule | first
        assert equal $workspace.id workspace-cycles
        assert equal $workspace.within $group.packages
        if 'scrinium-bib' in $group.packages {
            assert equal $config.analysis.features [scrinium-bib/library]
            for file in [bylaw-desktop.toml bylaw-runtime.toml] {
                let policy = read-config $file
                for rule in $policy.rule {
                    assert equal ($config.rule | where id == $rule.id) [$rule]
                }
                for row in ($policy.selectors | transpose key selector) {
                    assert equal ($config.selectors | get --optional $row.key) $row.selector
                }
            }
        } else {
            assert equal ($config.selectors | columns) $group.packages
            assert equal ($config.rule | length) 2
        }
        for name in $group.packages {
            if $name in [reference-runtime scrinium-bib] {
                assert equal ($config.selectors | get --optional $name) {packages: [$name]}
                assert ($"($name)-edges" not-in $config.rule.id)
                continue
            }
            assert ($"($name)-edges" in $config.rule.id)
            let binary = glob $"crates/($name)/src/bin/*.rs" | path parse | get --optional stem | default []
            let selector = $config.selectors | get --optional $name
            assert ($selector != null) $"Missing selector: ($name)"
            for target in [$name ...$binary] {
                assert ($"($target | str replace --all '-' _)::**" in $selector.modules)
            }
        }
    }
    # Refuse even well-formed JSON produced by a failing analysis command.
    let config = bylaw-config ($groups | first)
    assert error {
        analyze $config {|path|
            assert ($path | path exists)
            {exit_code: 1, stdout: '{}', stderr: 'analysis failed'}
        }
    }
    # A large informational probe must not hide a later failed desktop rule.
    let probe = '' | fill --width 5000 --character x
    let output = {
        report: {
            analysis_diagnostics: []
            rule_results: [
                {
                    rule_id: sample-edges
                    violations: [$probe]
                }
                {
                    rule_id: desktop-acyclic
                    violations: [cycle]
                }
            ]
        }
    } | to json --raw
    let message = try {
        analyze $config {|_| {exit_code: 1, stdout: $output, stderr: ''} }
    } catch {|err| $err.msg }
    assert ('desktop-acyclic' in $message and 'sample-edges' not-in $message)
}

def manifests [tasks: record]: nothing -> nothing {
    let paths = glob crates/*/Cargo.toml | path relative-to (pwd)
    let workspace = (read-config Cargo.toml).workspace
    for path in $paths {
        let package = read-config $path
        let dir = $path | path dirname
        assert equal $package.package.name ($dir | path basename)
        if $dir in $workspace.members {
            assert not (
                'workspace' in $package or 'patch' in $package or 'profile' in $package
            )
            assert $package.package.edition.workspace
        } else {
            assert ($dir in $workspace.exclude and 'workspace' in $package)
        }
    }
    for pair in [
        {prefix: 'fmt:', command: 'cargo fmt'}
        {prefix: 'clippy:', command: 'cargo clippy --locked'}
    ] {
        let commands = $tasks
        | transpose id task
        | where id starts-with $pair.prefix
        | each {|r| $r.task.run? | default [] }
        | flatten
        | where $it starts-with $pair.command
        for path in $paths {
            if 'workspace' in (read-config $path) {
                assert ($commands | any {|cmd| $path in $cmd }) $path
            }
        }
    }
    let product = $tasks.product:check.run
    for cmd in [
        'cargo clippy --locked'
        'nu --no-config-file scripts/qa/nextest.nu -- --locked'
    ] {
        let runs = $product | where $it starts-with $cmd | where $it !~ '--features probe'
        assert equal ($runs | length) 1
        assert ('--all-targets' in ($runs | first))
        for package in [reference-inference reference-runtime reference-pdf scrinium-bib] {
            assert ($"-p ($package)" in ($runs | first)) $package
        }
    }
    assert ('--workspace' not-in $tasks.clippy:core.run)
    let desktop = read-config crates/scrinium-bib/Cargo.toml
    assert equal $desktop.package.default-run scrinium-bib
    assert ('library' in $desktop.features.default)
    assert ('word' not-in $desktop.features)
    assert ('word-preview' not-in (read-config Cargo.toml).profile)
    assert ('reference-word-ffi' not-in $desktop.dependencies)
    assert not ('crates/reference-word-ffi/Cargo.toml' | path exists)
    assert not ('.github/workflows/word.yml' | path exists)
    assert ('crates/reference-word-docx/Cargo.toml' | path exists)
}

def version [text: string]: nothing -> record {
    match ($text | split row . | each {|part| $part | into int }) {
        [$major, $minor, $patch] => {
            {major: $major, minor: $minor, patch: $patch}
        }
        _ => { error make --unspanned $"Invalid version: ($text)" }
    }
}

def patched [name: string, text: string]: nothing -> bool {

    # RUSTSEC-2026-0751 and RUSTSEC-2026-0752 cover both D-Bus major versions.
    let v = version $text
    let min = match $name {
        zgvariant => { version 2.1.0 }
        zbus if $v.major == 5 => { version 5.19.3 }
        zbus => { version 6.12.0 }
        _ => { version 0.0.0 }
    }
    $v.major > $min.major or ($v.major == $min.major and (
        $v.minor > $min.minor or ($v.minor == $min.minor and $v.patch >= $min.patch)
    ))
}

def registry []: nothing -> nothing {
    assert error { patched zbus '5.19' }
    assert error { patched zbus 6.12.0.1 }
    assert not (patched zgvariant 2.0.99)
    assert not (patched zbus 5.19.2)
    assert (patched zbus 5.19.3)
    assert not (patched zbus 6.11.99)
    assert (patched zbus 6.12.0)
    let packages = read-config Cargo.lock | get package | where name in [zbus zvariant zgvariant]
    assert equal ($packages.name | uniq | sort) [zbus zgvariant zvariant]
    for row in $packages {
        assert equal $row.source registry+https://github.com/rust-lang/crates.io-index
        assert ($row.checksum | is-not-empty)
        assert (patched $row.name $row.version) $"Outdated package: ($row.name) ($row.version)"
    }
}

def main []: nothing -> nothing {
    scopes
    let tasks = (read-config mise.toml).tasks
    manifests $tasks
    registry
    let cfg = read-config qa/policy.toml
    policy $cfg {id: 'lint:rust-policy', scope: fast}
    policy $cfg {id: 'lint:bylaw', scope: full}
    policy $cfg {id: 'product:check', scope: full}
    policy $cfg {id: 'clippy:core', scope: fast}
    assert equal $tasks.lint:rust-policy.run 'nu --no-config-file scripts/qa/architecture.nu fast'
    assert equal $tasks.lint:bylaw.run 'nu --no-config-file scripts/qa/architecture.nu bylaw'
    print "Rust scope, tools and analysis contracts verified"
}
