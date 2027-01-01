use std/assert

# The pinned linter exits successfully for warnings. Exercise that case for real.
def main []: nothing -> nothing {
    let folder = mktemp --directory
    try {
        let file = $folder | path join example.nu
        for case in [
            {source: 'print hi', diagnostic: '', ok: true}
            {source: 'print "hi"', diagnostic: ': hint(', ok: true}
            {source: 'let unused = [1]', diagnostic: ': warning(', ok: false}
            {source: 'let broken = (', diagnostic: ': error(', ok: false}
        ] {
            $case.source | save --raw --force $file
            let result = nu --no-config-file scripts/qa/lint-nu.nu $folder | complete
            assert equal ($result.exit_code == 0) $case.ok $result.stderr
            assert ($case.diagnostic in $result.stdout) $result.stdout
        }
        let failure = nu --no-config-file scripts/qa/lint-nu.nu ($folder | path join absent) | complete
        assert ($failure.exit_code != 0)
    } finally {
        rm --recursive $folder
    }
}
