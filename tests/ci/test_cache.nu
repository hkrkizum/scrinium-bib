use std/assert
use ../../scripts/ci/cache.nu [cargo-env compiled report]

# Pinned rust-cache v2.9.3: main runs 53120925207 and 53132231452.
def key [values: record]: nothing -> string {
    let compiler = '1.100.1 x86_64-unknown-linux-gnu 20ddd01716a87c0fcf06ae4752d85a4abc15bcdf'
    let fields = $values | transpose key value | sort-by key | each {|v| $"($v.key)=($v.value)" } | str join
    ($compiler + $fields) | sha1sum | str substring 0..<8
}

def restore []: nothing -> nothing {
    let envs = cargo-env desktop
    assert equal $envs {CARGO_BUILD_JOBS: '2' CARGO_INCREMENTAL: '0' CARGO_TERM_COLOR: always}
    assert equal (key $envs) f9f48f0d
    assert equal (key ($envs | reject CARGO_TERM_COLOR)) 1fd829d9
    assert equal (cargo-env cross).CARGO_BUILD_JOBS '4'
    assert error { cargo-env other }
    let values = {
        START: '10.5'
        RESTORE_START: '44.5'
        CLEAN: 'true'
        NIX_RESULT: success
        NIX_LOOKUP: 'true'
        NIX_RESTORED: key
        RESTORE_RESULT: success
        RESTORE_EXACT: 'false'
    }
    let miss = report $values 90.0
    assert ('Nix | Hit | 34.0' in $miss)
    assert ('Cargo | Exact miss | 45.5' in $miss)
    assert ('No compiled dependencies observed' in $miss)
    for sample in [
        [
            {RESTORE_EXACT: 'true'}
            'Cargo | Exact hit'
        ]
        [
            {CLEAN: 'false'}
            'Already present'
        ]
        [
            {NIX_RESTORED: ''}
            'Lookup hit only'
        ]
        [
            {NIX_RESTORED: '', NIX_LOOKUP: 'false'}
            'Nix | Miss'
        ]
        [
            {NIX_RESULT: failure}
            'Nix | failure'
        ]
        [
            {RESTORE_RESULT: skipped, RESTORE_START: ''}
            'Cargo | skipped | -'
        ]
        [
            {RESTORE_EXACT: ''}
            'Cargo | Unknown'
        ]
    ] {
        assert (($sample | last) in (report ($values | merge ($sample | first)) 90.0))
    }
    try {
        touch other.rlib
        mkdir crates/scrinium-bib/target/debug
        touch crates/scrinium-bib/target/debug/stale.rlib
        assert not (compiled)
        for path in [
            target/debug/deps/liba.rmeta
            crates/docx-compare/target/debug/deps/docx.rlib
            crates/pdf-compare/target/debug/build/a/hash/out/liba.rlib
            crates/inference-compare/target/debug/deps/model.rmeta
        ] {
            mkdir ($path | path dirname)
            touch $path
            assert (compiled)
            assert ('Compiled dependencies restored' in (report $values 90.0))
            rm $path
        }
    } catch {|err| error make --unspanned $"Dependency cache fixture failed: ($err.rendered)" }
}

def main []: nothing -> nothing {
    let original = $env.PWD
    let tmp = mktemp --directory | str trim
    try {
        let action = open .github/actions/nu/action.yml | get runs.steps | first | get run
        assert (
            $action =~ '(?s)https://github.com/nushell/nushell/releases/download/.+sha256sum --check.+tar .+--version'
        )
        let setup = open --raw .github/actions/setup/action.yml
        assert (
            $setup =~ '(?s)uses: ./.github/actions/nu.+cache.nu start.+install-nix-action@.+cache.nu cargo.+Swatinem/rust-cache@.+if: always\(\).+cache.nu report'
        )
        for item in [
            steps.nix.outputs.restored-key
            steps.nix.outputs.hit-primary-key
            steps.rust.outputs.cache-hit
            steps.rust.outcome
            steps.nix.outcome
            'shared-key: ${{ inputs.lane }}-${{ steps.cache.outputs.key }}'
            'save-if: ${{ steps.cache.outputs.save }}'
            scripts/dev/welcome.nu
            scripts/dev/check-setup.nu
            rust-toolchain.toml
        ] { assert ($item in $setup) $item }
        let rust = $setup | from yaml | get runs.steps | where id? == rust | first
        let roots = $rust.with.workspaces | lines | each { str trim } | compact --empty
        assert equal ($roots | first) .
        let comparisons = $roots | skip 1 | str join ' '
        let matches = $comparisons | parse --regex "inputs.profile == 'desktop' && '(?<path>crates/[a-z-]+)'"
        assert equal ($matches.path | sort) [crates/docx-compare crates/inference-compare crates/pdf-compare]
        assert equal ($comparisons | parse --regex crates/ | length) 3
        cd $tmp
        restore
        let script = $original | path join scripts/ci/cache.nu
        load-env {
            PROFILE: desktop
            GITHUB_OUTPUT: out
            GITHUB_ENV: env
            GITHUB_STEP_SUMMARY: summary
        }
        nu --no-config-file $script start
        assert equal (open --raw env | lines | length) 3
        nu --no-config-file $script cargo
        assert ('clean=true' in (open --raw out))
        assert equal (
            open --raw out
            | lines
            | where $it starts-with start=
            | length
        ) 2
        load-env {
            START: "10.5"
            RESTORE_START: "44.5"
            CLEAN: "true"
            NIX_RESULT: success
            NIX_LOOKUP: "true"
            NIX_RESTORED: key
            RESTORE_RESULT: success
            RESTORE_EXACT: "false"
        }
        let end = nu --no-config-file $script report | complete
        assert equal $end.exit_code 0
        assert ("Nix | Hit | 34.0" in (open --raw summary))
    } finally {
        cd $original
        rm --recursive $tmp
    }
    print "Cache initialization and restore checks passed"
}
