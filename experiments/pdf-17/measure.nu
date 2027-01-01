#!/usr/bin/env nu

# Run serially, reversing the order of the two engines in each round.
def collect-runs [release: path, trial: record]: nothing -> nothing {
    let pdf = $trial.pdf
    let width = $trial.width
    let folder = $trial.folder
    let driver = $release | path join measure-pdf
    mut runs = {
        pdfium: []
        hayro: []
    }
    for repeat in 0..5 {
        let order = if $repeat mod 2 == 0 { [pdfium hayro] } else { [hayro pdfium] }
        for engine in $order {
            let target = $folder | path join $engine
            try { mkdir $target } catch {|err| error make --unspanned $"Cannot create ($target): ($err.msg)" }
            let binary = $release | path join $"probe-($engine)"
            let report = ^$driver sample $binary $pdf $width $target | complete
            if $report.exit_code != 0 {
                error make --unspanned $"Failed ($engine) at ($width) for ($pdf): ($report.stderr)"
            }
            let samples = try {
                $runs | get --optional $engine | append ($report.stdout | from json)
            } catch {|err|
                error make --unspanned $"Invalid report from ($engine): ($err.msg)"
            }
            $runs = $runs | update $engine $samples
        }
    }
    let file = $folder | path join runs.json
    try {
        $runs | to json --raw | save --raw --force $file
    } catch {|err| error make --unspanned $"Cannot save ($file): ($err.msg)" }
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
        let metrics = try {
            $summary.stdout | from json
        } catch {|err| error make --unspanned $"Invalid summary from ($engine): ($err.msg)" }
        $row | merge $metrics | select width case engine open_ms first_ms open_first_ms warm_ms text_ms peak_mib | to csv --noheaders | print --no-newline
    }
}

# Measure the first pages from a trusted directory of local PDF fixtures.
def main [
    corpus: path # Local directory of PDF fixtures
    output: path # Directory for the measured frames and raw reports
    --release: path # Directory containing the driver and both probes
]: nothing -> nothing {
    let binaries = if $release == null {
        $env.FILE_PWD | path dirname --num-levels 2 | path join crates pdf-compare target release
    } else {
        $release | path expand
    }
    let pdfs = try {
        ls --all $corpus | where type == file and name ends-with '.pdf' | get name | sort
    } catch {|err|
        error make --unspanned $"Cannot list ($corpus): ($err.msg)"
    }
    if $nu.os-info.name != 'linux' or ($pdfs | is-empty) {
        error make --unspanned 'Linux and PDF fixtures required'
    }
    print 'width,case,engine,open_ms,first_ms,open_first_ms,warm_ms,text_ms,peak_mib'
    for width in [1200 2400] {
        for pdf in $pdfs {
            let folder = $output | path join ($width | into string) ($pdf | path parse | get stem)
            collect-runs $binaries {pdf: $pdf, width: $width, folder: $folder}
        }
    }
}
