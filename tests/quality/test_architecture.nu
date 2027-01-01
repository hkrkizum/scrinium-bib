use std/assert
use ../../scripts/qa/architecture.nu [workspaces bylaw-config analyze]

def policy [cfg: record, id: string, scope: string]: nothing -> nothing {
    let rows = $cfg.check | where id == $id
    assert equal ($rows | length) 1
    assert equal $rows.0.scope $scope
    assert equal $rows.0.status active
}

def headless []: nothing -> nothing {
    let groups = workspaces
    let expected = glob crates/*/Cargo.toml | path dirname | path basename | where {|name|
        $name not-in [scrinium-bib reference-runtime]
    } | sort
    assert equal ($groups.packages | flatten | sort) $expected
    for group in $groups {
        let config = bylaw-config $group | to toml | from toml
        assert equal $config.analysis.incomplete deny
        assert equal $config.analysis.target_kinds [library binary]
        assert equal $config.analysis.packages $group.packages
        assert equal ($config.selectors | columns | sort) ($group.packages | sort)
        assert equal $config.rule.0.id workspace-cycles
        for name in $group.packages {
            assert ($"($name)-edges" in $config.rule.id)
            let binary = glob $"crates/($name)/src/bin/*.rs" | path parse | get -o stem | default []
            let modules = $config.selectors | get $name | get modules
            for target in [$name ...$binary] {
                assert ($"($target | str replace -a '-' '_')::**" in $modules)
            }
        }
    }
    # Refuse even well-formed JSON produced by a failing analysis command.
    assert error {
        analyze $groups.0 {|path|
            assert ($path | path exists)
            {exit_code: 1, stdout: '{}', stderr: 'analysis failed'}
        }
    }
}

def manifests [tasks: record]: nothing -> nothing {
    let paths = glob crates/*/Cargo.toml | path relative-to (pwd)
    for name in [
        scrinium-bib
        reference-pdf
        reference-runtime
        reference-inference
        docx-compare
        pdf-compare
        inference-compare
    ] {
        let package = open $"crates/($name)/Cargo.toml"
        assert ('workspace' in $package)
        assert equal $package.package.name $name
    }
    for pair in [
        {prefix: 'fmt:', command: 'cargo fmt'}
        {prefix: 'clippy:', command: 'cargo clippy --locked'}
    ] {
        let commands = $tasks
        | transpose id task
        | where {|r| $r.id | str starts-with $pair.prefix }
        | each {|r| $r.task.run? | default [] }
        | flatten
        | where {|cmd| $cmd | str starts-with $pair.command }
        for path in $paths {
            if 'workspace' in (open $path) {
                assert ($commands | any {|cmd| $path in $cmd }) $path
            }
        }
    }
    let runtime = $tasks.runtime:check
    assert ('clippy:runtime' in $runtime.depends)
    for package in [reference-inference reference-runtime] {
        let path = $"crates/($package)/Cargo.toml"
        assert ($runtime.run | any {|cmd|
            ($cmd | str starts-with 'cargo nextest run --locked') and $path in $cmd
        }) $path
    }
    let desktop = open crates/scrinium-bib/Cargo.toml
    assert equal $desktop.package.default-run scrinium-bib
    assert ('library' in $desktop.features.default)
    assert ('word' not-in $desktop.features)
    assert ('word-preview' not-in $desktop.profile)
    assert ('reference-word-ffi' not-in $desktop.dependencies)
    assert not ('crates/reference-word-ffi/Cargo.toml' | path exists)
    assert not ('.github/workflows/word.yml' | path exists)
    assert ('crates/reference-word-docx/Cargo.toml' | path exists)
}

def registry []: nothing -> nothing {
    let packages = open --raw crates/scrinium-bib/Cargo.lock | from toml | get package
    for row in ($packages | where name in [zbus zvariant zgvariant]) {
        assert equal $row.source 'registry+https://github.com/rust-lang/crates.io-index'
        assert ($row.checksum | is-not-empty)
        # RUSTSEC-2026-0751 and RUSTSEC-2026-0752 cover both D-Bus major versions.
        let v = $row.version | split row '.' | each {|part| $part | into int }
        let min = match $row.name {
            zgvariant => [2 1 0]
            zbus => {
                if $v.0 == 5 { [5 19 3] } else { [6 12 0] }
            }
            _ => [0 0 0]
        }
        assert (
            $v.0 > $min.0 or (
                $v.0 == $min.0 and ($v.1 > $min.1 or ($v.1 == $min.1 and $v.2 >= $min.2))
            )
        )
    }
}

def main []: nothing -> nothing {
    headless
    let tasks = (open mise.toml).tasks
    manifests $tasks
    registry
    let cfg = open qa/policy.toml
    policy $cfg 'lint:rust-policy' fast
    policy $cfg 'lint:bylaw' full
    policy $cfg 'runtime:check' full
    policy $cfg 'clippy:core' fast
    assert equal $tasks.lint:rust-policy.run 'nu --no-config-file scripts/qa/architecture.nu fast'
    assert equal $tasks.lint:bylaw.run 'nu --no-config-file scripts/qa/architecture.nu bylaw'
    print "Rust scope, tools and analysis contracts verified"
}
