#!/usr/bin/env nu

# Save raw first-page text and the same ASCII query metadata as the study.
def prepare [pdf: path, expected: record]: nothing -> nothing {
    try {
        if (open --raw $pdf | hash sha256) != $expected.checksum {
            error make --unspanned $"Unexpected input: ($pdf)"
        }
        let text = pdftotext -enc UTF-8 -raw -f 1 -l 1 $pdf - | complete
        if $text.exit_code != 0 {
            error make --unspanned $"Poppler failed for ($pdf): ($text.stderr)"
        }
        let path = $pdf | path parse
        $text.stdout | save --force --raw ($path | update extension txt | path join)
        $expected.queries | save --force --raw ($path | update extension json | path join)
    } catch {|err|
        error make --unspanned $"Cannot prepare ($pdf): ($err.msg)"
    }
}

# Verify two user-supplied files before using them as comparison inputs.
def main [
    folder: path # Local directory containing joss.pdf and stat.pdf
]: nothing -> nothing {
    prepare (
        $folder | path expand | path join joss.pdf
    ) {
        checksum: "0569cd3d34fd1dcab25b8e39a6c1052280dfc2e71c51b9ae9d80724426fbe5aa"
        queries: '{"queries": ["This Python module uses matplotlib", "Markov Chain Monte Carlo", "scatterplot matrix", "10.21105/joss.00024", "corner.py"]}'
    }
    prepare (
        $folder | path expand | path join stat.pdf
    ) {
        checksum: "05c59a2a1a3ac9778c0ce4f7d62eb28594826bafaebfee7776e10ab3bc539952"
        queries: '{"queries": ["\u4eba\u53e3\u63a8\u8a08", "12359", "\u524d\u5e74\u540c\u6708\u306b\u6bd4\u3079\u6e1b\u5c11", "\u65e5\u672c\u4eba\u4eba\u53e3"]}'
    }
}
