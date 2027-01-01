use std/assert
use ../../scripts/qa/external.nu [verify-file verify-manual]
def main []: nothing -> nothing {
    try {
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
