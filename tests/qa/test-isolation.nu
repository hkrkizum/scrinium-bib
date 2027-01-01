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
        let paths = glob crates/*/Cargo.toml
        assert ($paths | is-not-empty)
        for path in $paths {
            let manifest = open $path
            check-dependencies $manifest.package.name $manifest
        }
    } catch {|err| error make --unspanned $err.msg }
}
