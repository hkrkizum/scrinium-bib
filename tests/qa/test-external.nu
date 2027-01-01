use std/assert
use ../../scripts/qa/external.nu [verify-file verify-manual model-targets]
def main []: nothing -> nothing {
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
