use ../read.nu [read-text read-config]
# Keep the Nix input closure small, even when Git cannot consume SHA-256 repositories.
use std/assert

def main []: nothing -> nothing {
    let bootstrap = read-text scripts/dev.nu
    let welcome = read-text scripts/dev/welcome.nu
    assert ('open --raw Cargo.lock' in $welcome)
    assert ('crates/scrinium-bib/Cargo.lock' not-in $welcome)
    let watch = read-text .envrc
    let flake = read-text flake.nix
    for path in [scripts/dev/check-setup.nu scripts/dev/welcome.nu] {
        assert (($path | path type) == file)
        for text in [$bootstrap $watch $flake] {
            assert ($path in $text)
        }
    }
    assert ('path join scripts dev' in $bootstrap)
    for path in [scripts/dev.nu scripts/git-hooks/prepare-commit-msg] {
        assert (git ls-files -s -- $path | str starts-with '100755 ')
    }
    for path in [
        scripts/build/linux-runtime.nu
        scripts/release/dist.nu
        scripts/release/windows-installer.nsi
        tests/distribution/test-dist.nu
        tests/dev/test-create-pr.nu
        qa/yomiyasu.toml
    ] {
        assert (($path | path type) == file)
    }
    assert ('scripts/release/dist.nu' in (read-config dist-workspace.toml | to json))
}
