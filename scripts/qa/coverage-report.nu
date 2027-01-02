use coverage-html.nu html-report

# Divide once, after summing the line counts. Package averages bias small crates.
def totals [rows: table]: nothing -> record {
    if ($rows | is-empty) { error make --unspanned 'Missing coverage files' }
    let count = $rows.count | math sum
    let covered = $rows.covered | math sum
    if $count <= 0 { error make --unspanned 'No measurable lines' }
    {
        covered: $covered
        count: $count
        percent: (100.0 * $covered / $count | math round --precision 2)
    }
}

# llvm-cov has already merged the counters from every binary at this point.
export def aggregate [files: table, ...packages: string]: nothing -> record {
    let root = ($env.PWD | path expand) + (char path_sep)
    let rows = $files | each {|file|
        let full = $file.filename | path expand --no-symlink
        if not ($full | str starts-with $root) { return null }
        let path = $full | str substring ($root | str length)..
        if $path !~ '^crates/[^/]+/src/.+\.rs$' or $path =~ '(/tests?/|[/_]tests?\.rs$)' { return null }
        let name = $path | parse 'crates/{name}/src/{file}' | first | get name
        if $name not-in $packages { return null }
        let row = $file.summary.lines
        if ($row.count | describe) != int or ($row.covered | describe) != int or $row.count < $row.covered or $row.covered < 0 {
            error make --unspanned $"Invalid coverage counts in ($path)"
        }
        {
            package: $name
            path: $path
            count: $row.count
            covered: $row.covered
            missed: $file.missed
        }
    } | sort-by path
    if ($rows | is-empty) or ($rows.path | uniq | length) != ($rows | length) {
        error make --unspanned 'Missing or repeated source files'
    }
    let summary = $packages | sort | each {|name|
        if $name !~ '^[a-z0-9_-]+$' or $name not-in $rows.package { error make --unspanned $"Missing or invalid package ($name)" }
        totals ($rows | where package == $name) | insert package $name
    }
    {
        files: $rows
        packages: $summary
        totals: (totals $rows)
    }
}

def rate [row: record]: nothing -> string {
    $"($row.percent | into string --decimals 1)%"
}

# Publish counts, missed line numbers and test names only. The report never contains source text.
export def write-report [site: path, report: record]: record -> string {
    let meta = $in
    let all = $report.totals
    let percent = rate $all
    let day = $meta.day
    if $day !~ '^\d{4}-\d{2}-\d{2}$' or $meta.run !~ ^\d+$ or $meta.sha !~ '^([0-9a-f]{40}|[0-9a-f]{64})$' {
        error make --unspanned 'Invalid coverage provenance'
    }
    let url = 'https://github.com/hkrkizum/scrinium-bib/actions/runs/' + $meta.run
    let scope = 'Schema 2. Linux x86_64. Physical Rust src/ lines. Excludes inline tests, dedicated tests, QA, experiments, doctests and desktop E2E.'
    let info = $"($percent) - ($all.covered) / ($all.count) lines - ($day) UTC"
    let overview = $report.packages | each {|row|
        $"| ($row.package) | ($row.covered) / ($row.count) | (rate $row) |"
    }
    let summary = [
        $"## Rust coverage - ($info)"
        $scope
        ("Commit " + $meta.sha + " - [workflow run](" + $url + ")")
        $"($meta.rust) - ($meta.llvm)"
        $"($meta.tests | length) tests. Property cases ($meta.cases), seed ($meta.seed)."
        ''
        '| Package | Lines | Covered |'
        '| --- | ---: | ---: |'
        ...$overview
        ''
    ] | str join (char nl)
    let svg = '<svg xmlns="http://www.w3.org/2000/svg" width="257" height="20" role="img" aria-label="Linux Rust lines: ' + $percent + ' on ' + $day + '">
<title>Linux Rust lines: ' + $percent + ' on ' + $day + '</title>
<rect width="257" height="20" rx="3" fill="#00468b"/>
<path fill="#384654" d="M3 0H123V20H3Q0 20 0 17V3Q0 0 3 0Z"/>
<g font-family="Verdana,sans-serif" font-size="11" text-anchor="middle" fill="white">
<text x="61" y="14">Rust lines (Linux)</text>
<text x="190" y="14">' + $percent + ' &#183; ' + $day + '</text>
</g></svg>'
    try {
        (
            $report
            | merge $meta
            | insert scope $scope
            | insert schema 2
        ) | to json | save --raw ($site | path join report.json)
        html-report $meta.sha $report.files | save --raw ($site | path join index.html)
        $svg | save --raw ($site | path join coverage.svg)
        ($summary + '[Files, tests and toolchain (JSON)](report.json)') | save --raw ($site | path join summary.md)
    } catch {|err| error make $err.raw }
    $summary + 'See index.html and report.json in the artifacts of this run.'
}
