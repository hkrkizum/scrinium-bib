#!/usr/bin/env nu

# Run serially, reversing the order of the two engines in each round.
def collect-runs [
    release: path
    pdf: path
    width: int
    folder: path
] {
    let driver = $release | path join measure-pdf
    mut runs = {
        pdfium: []
        hayro: []
    }
    for repeat in 0..5 {
        let order = if $repeat mod 2 == 0 { [pdfium hayro] } else { [hayro pdfium] }
        for engine in $order {
            let target = $folder | path join $engine
            mkdir $target
            let binary = $release | path join $"probe-($engine)"
            let report = ^$driver sample $binary $pdf $width $target | complete
            if $report.exit_code != 0 {
                error make --unspanned $"Failed ($engine) at ($width) for ($pdf): ($report.stderr)"
            }
            let samples = $runs | get $engine | append ($report.stdout | from json)
            $runs = $runs | update $engine $samples
        }
    }
    let file = $folder | path join runs.json
    $runs | to json --raw | save --raw --force $file
    for engine in [pdfium hayro] {
        let summary = ^$driver summary $file $engine | complete
        if $summary.exit_code != 0 {
            error make --unspanned $"Failed to summarize ($engine): ($summary.stderr)"
        }
        let row = {
            width: $width
            case: ($pdf | path parse | get stem)
            engine: $engine
        }
        $row | merge ($summary.stdout | from json) | select width case engine open_ms first_ms open_first_ms warm_ms text_ms peak_mib | to csv --noheaders | print --no-newline
    }
}

# Measure the first pages from a trusted directory of local PDF fixtures.
def main [corpus: path, output: path, --release: path] {
    let binaries = if $release == null {
        $env.FILE_PWD | path dirname --num-levels 2 | path join crates pdf-compare target release
    } else {
        $release | path expand
    }
    let pdfs = ls --all $corpus | where type == file and name ends-with '.pdf' | get name | sort
    if $nu.os-info.name != 'linux' or ($pdfs | is-empty) {
        error make --unspanned 'Linux and PDF fixtures required'
    }
    print 'width,case,engine,open_ms,first_ms,open_first_ms,warm_ms,text_ms,peak_mib'
    for width in [1200 2400] {
        for pdf in $pdfs {
            let folder = $output | path join ($width | into string) ($pdf | path parse | get stem)
            collect-runs $binaries $pdf $width $folder
        }
    }
}
