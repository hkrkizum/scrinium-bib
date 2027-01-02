use std/assert
use ../../scripts/qa/external.nu [verify-file verify-manual model-targets]

# Each model check must fail independently if its test disappears.
def check-model-runs []: nothing -> nothing {
    let dir = mktemp --directory
    try {
        let cargo = $dir | path join cargo
        '#!/usr/bin/env -S nu --no-config-file
def --wrapped main [...args: string] {
    ($args | to json --raw | append "" | str join (char nl)) | save --append --raw $env.CALLS
    if ($args | last | str contains $env.MISSING) { exit 4 }
}
' | save --raw $cargo
        chmod +x $cargo
        touch ($dir | path join model.onnx) ($dir | path join tokenizer.json)
        load-env {
            PATH: ($env.PATH | prepend $dir)
            CALLS: ($dir | path join calls)
            SCRINIUM_TEST_RTEN: $dir
            SCRINIUM_RTEN_CANDIDATE: $cargo
            MISSING: absent
        }
        let ok = nu --no-config-file scripts/qa/external.nu verify --product | complete
        assert equal $ok.exit_code 0 $ok.stderr
        let calls = open --raw $env.CALLS | lines | each {|line| $line | from json }
        let cases = [
            rten_candidate_round_trip
            rten_real_graph_is_single_input_and_repeatable_when_requested
        ]
        assert equal ($calls | length) ($cases | length)
        for name in $cases {
            let filter = 'package(=reference-runtime) & test(=services::semantic::tests::' + $name + ')'
            let flags = [
                '--ignore-default-filter'
                '--no-tests'
                fail
                '--success-output'
                immediate
            ]
            let expected = [
                nextest
                run
                '--locked'
                ...(model-targets --product)
                ...$flags
                '-E'
                $filter
            ]
            assert ($expected in $calls)
            $env.MISSING = $name
            let failed = nu --no-config-file scripts/qa/external.nu verify --product | complete
            assert ($failed.exit_code != 0)
        }
    } finally {
        rm --recursive $dir
    }
}

def main []: nothing -> nothing {
    check-model-runs
    try {
        let tasks = open mise.toml | get tasks
        let tests = $tasks.product:check.run | where $it starts-with 'nu --no-config-file scripts/qa/nextest.nu --' | first
        let compiled = model-targets --product | str join ' '
        assert equal $tests $"nu --no-config-file scripts/qa/nextest.nu -- --locked ($compiled) --run-ignored all --ignore-default-filter --no-tests fail"
        assert equal (model-targets) ['-p' reference-runtime '--lib']
        assert equal $tasks.library:verify-model.run 'nu --no-config-file scripts/qa/external.nu verify'
        with-env {SCRINIUM_TEST_RTEN: '' SCRINIUM_RTEN_CANDIDATE: ''} {
            let missing = nu --no-config-file scripts/qa/external.nu verify | complete
            assert ($missing.exit_code != 0)
            assert ('Set SCRINIUM_TEST_RTEN' in $missing.stderr)
        }
        let cfg = open qa/external.toml
        let guide = open --raw docs/installation-ja.md
        verify-manual $cfg $guide
        for key in [$cfg.model.sha256 $cfg.tokenizer.sha256 $cfg.revision] {
            assert error { verify-manual $cfg ($guide | str replace --all $key mismatch) }
        }
        let file = mktemp
        try {
            "valid" | save --force $file
            let hash = "valid" | hash sha256
            verify-file $file $hash
            "tampered" | save --force $file
            assert error { verify-file $file $hash }
        } finally { rm $file }
    } catch {|err| error make --unspanned $err.msg }
}
