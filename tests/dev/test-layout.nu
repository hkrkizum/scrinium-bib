# Keep the Nix input closure small, even when Git cannot consume SHA-256 repositories.
use std/assert

def main []: nothing -> nothing {
    let bootstrap = open --raw scripts/dev.nu
    let watch = open --raw .envrc
    let flake = open --raw flake.nix
    for path in [scripts/dev/check-setup.nu scripts/dev/welcome.nu] {
        assert (($path | path type) == file)
        for text in [$bootstrap $watch $flake] {
            assert ($text | str contains $path)
        }
    }
    assert ($bootstrap | str contains 'path join scripts dev')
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
    assert (
        (open dist-workspace.toml | to json)
        | str contains 'scripts/release/dist.nu'
    )
}
