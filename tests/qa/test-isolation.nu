use std/assert
use ../../scripts/qa/isolation.nu [check-dependencies check-package]

def main []: nothing -> nothing {
    try {
        let package = open dist-workspace.toml | get package
        let nsis = open --raw scripts/release/windows-installer.nsi
        check-package $package $nsis
        assert error { check-package ($package | update binaries [scrinium-bib desktop-qa]) $nsis }
        assert error { check-package $package ($nsis + "\n File desktop-qa.exe") }
        let alias = {
            target: {
                windows: {
                    dependencies: {
                        foo: {package: scrinium-e2e}
                    }
                }
            }
        }
        assert error { check-dependencies scrinium-bib $alias }
        let internal = {
            dependencies: {
                foo: {path: ../reference-storage}
            }
        }
        assert error { check-dependencies scrinium-e2e $internal }
        let helper = {
            dependencies: {
                builder: {package: scrinium-qa}
            }
        }
        assert error { check-dependencies reference-storage $helper }
        assert error { check-dependencies scrinium-qa $internal }
        let workspace = cargo metadata --locked --no-deps --format-version 1 | from json
        let members = $workspace.packages.name | sort
        let desktop = [reference-inference reference-pdf reference-runtime scrinium-bib]
        let experiments = [docx-compare inference-compare pdf-compare]
        let expected = glob crates/*/Cargo.toml | path dirname | path basename | where $it not-in $experiments | sort
        assert equal $members $expected
        let defaults = $workspace.packages | where id in $workspace.workspace_default_members | get name | sort
        assert equal $defaults ($members | where $it not-in $desktop)
        for name in $members {
            let dir = "crates" | path join $name
            assert not ($dir | path join Cargo.lock | path exists)
            let child = open ($dir | path join Cargo.toml)
            assert $child.lints.workspace
            assert $child.package.version.workspace
        }
        for name in $experiments {
            let dir = "crates" | path join $name
            assert ($dir | path join Cargo.lock | path exists)
            let own = cargo metadata --locked --no-deps --format-version 1 --manifest-path ($dir | path join Cargo.toml) | from json
            assert equal $own.workspace_root ($dir | path expand)
            assert equal $own.packages.name [$name]
        }
        let core = open deny.toml
        assert equal ($core.graph.exclude | sort) $desktop
        let product = open qa/deny-product.toml
        for rules in [$core $product] {
            assert equal $rules.bans.multiple-versions deny
            assert equal $rules.bans.wildcards deny
            assert not ('skip-tree' in $rules.bans)
            for exception in $rules.bans.skip {
                assert ($exception.crate =~ '^[A-Za-z0-9_-]+@=[0-9]+\.[0-9]+\.[0-9]+$')
                assert ($exception.reason | str trim | is-not-empty)
            }
        }
        assert equal ($product.graph.targets | sort) [x86_64-pc-windows-gnu x86_64-unknown-linux-gnu]
        assert equal (open qa/deny-experiments.toml | get bans.multiple-versions) warn
        let tasks = open mise.toml | get tasks
        let audit = $tasks.deny:product.run | str join ' '
        for arg in [
            '--config qa/deny-product.toml'
            '--manifest-path crates/scrinium-bib/Cargo.toml'
            '--exclude-dev'
            '--features library'
            'bans licenses sources'
            'qa-tool -- product-dependencies'
        ] { assert ($arg in $audit) }
        assert not ('--warn duplicate' in $audit)
        for name in $experiments {
            let command = $tasks.qa:audit:adapters.run | where $"crates/($name)/Cargo.toml" in $it
            assert ('--config qa/deny-experiments.toml' in ($command | first))
        }
        let paths = glob crates/*/Cargo.toml
        assert ($paths | is-not-empty)
        for path in $paths {
            let manifest = open $path
            check-dependencies $manifest.package.name $manifest
        }
    } catch {|err| error make --unspanned $err.msg }
}
