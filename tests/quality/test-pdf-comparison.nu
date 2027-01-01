use std/assert

# Require the actual rejection, not just a nonzero exit from a missing script.
def rejected [args: list<string>, reason: string]: nothing -> nothing {
    let result = nu --no-config-file ...$args | complete
    assert ($result.exit_code != 0 and $reason in $result.stderr) $result.stderr
}

def main []: nothing -> nothing {
    let temp = mktemp --directory
    try {
        let bad = $temp | path join joss.pdf
        rejected [experiments/pdf-17/measure.nu $temp $temp] 'Linux and PDF fixtures required'
        'damaged' | save --raw $bad
        rejected [experiments/pdf-17/public_cases.nu $temp] 'Unexpected input'
        rejected [experiments/pdf-17/pdfium.nu linux $temp '--archive' $bad] 'checksum mismatch'
        for item in [pdfium joss.txt joss.json] {
            assert not ($temp | path join $item | path exists)
        }
    } finally {
        rm --recursive $temp
    }
}
