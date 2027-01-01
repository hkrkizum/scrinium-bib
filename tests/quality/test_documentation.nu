use ../read.nu [read-text]
use ../../scripts/ci/scope.nu document-kind
use std/assert

# ATX headings and inline links used by the manuals, including images.
def scan [source: string]: nothing -> record {
    mut headings = []
    mut links = []
    mut fence = ""
    for row in ($source | lines | enumerate) {
        let line = $row.item
        if $fence != "" {
            if ($line | str trim) == $fence { $fence = "" }
            continue
        }
        let start = $line | parse --regex '^ {0,3}(?<fence>\x60{3,}|~{3,})'
        if ($start | is-not-empty) {
            $fence = $start | first | get fence
            continue
        }
        if $line =~ '^#{1,6}\s+' {
            let title = $line | str replace --regex '^#+\s+' '' | str trim | str lowercase
            let words = $title | str replace --all --regex '[^\w -]' ''
            let base = $words | str replace --all ' ' '-'
            mut slug = $base
            mut suffix = 0
            while $slug in $headings {
                $suffix += 1
                $slug = $"($base)-($suffix)"
            }
            $headings ++= [$slug]
        }
        if $line !~ '\]\(' { continue }
        let text = $line | str replace --all --regex '\x60[^\x60]*\x60' ''
        for link in ($text | parse --regex '\]\((?<ref>[^\s)]+)') {
            if $link.ref !~ '^(?:[a-zA-Z][\w+.-]*:|//)' {
                $links ++= [
                    {
                        line: ($row.index + 1)
                        ref: $link.ref
                    }
                ]
            }
        }
    }
    {headings: $headings, links: $links}
}

def check-link [origin: record, link: record]: nothing -> nothing {
    let file = $origin.file
    let root = $origin.root
    let pages = $origin.pages
    let context = $"($file):($link.line): ($link.ref)"
    let parts = $link.ref | split row '#' --number 2
    let relative = $parts | first | str replace --regex '\?.*$' '' | url decode
    let target = if $relative == "" {
        $file
    } else {
        $file | path dirname | path join $relative | path expand
    }
    if not ($target | str starts-with ($root + (char path_sep))) or not ($target | path exists) {
        error make --unspanned $"Missing or out-of-tree link: ($context)"
    }
    if ($parts | length) == 2 {
        let fragment = $parts | last | url decode
        if $fragment != "" and ($target | str ends-with .md) {
            let page = $pages | get --optional $target | default { scan (read-text $target) }
            if $fragment not-in $page.headings { error make --unspanned $"Unknown heading: ($context)" }
        } else if $fragment =~ ^L\d+$ {
            let number = $fragment | str substring 1.. | into int
            if $number < 1 or $number > (read-text $target | lines | length) {
                error make --unspanned $"Source line outside file: ($context)"
            }
        }
    }
    if ($target | str ends-with .png) and (try {
        open --raw $target | first 8
    } catch {|err|
        error make $err.raw
    }) != 0x[89 50 4e 47 0d 0a 1a 0a] {
        error make --unspanned $"Invalid PNG signature: ($context)"
    }
}

def quarto [source: string]: nothing -> record {
    match ($source | split row "---\n" --number 3) {
        ["", $header, $body] => { {header: $header, body: $body} }
        _ => { error make --unspanned 'Expected Quarto front matter' }
    }
}

def check-example []: nothing -> nothing {
    let guide = read-text docs/getting-started-ja.md
    let bib = read-text examples/getting-started/forest.bib
    let draft = read-text examples/getting-started/forest.qmd
    assert (
        '../examples/getting-started/forest.bib' in (read-text docs/installation-ja.md)
    )
    assert ('../examples/getting-started/forest.bib' in $guide)
    assert ('../examples/getting-started/forest.qmd' in $guide)
    assert ($bib =~ '(?s)^@article\{Aoki2024,.*\n\}\s*$')
    for field in [author title journal year] {
        assert ($bib =~ ('(?m)^\s*' + $field + '\s*=\s*\{[^{}]+\}'))
    }
    let parts = quarto $draft
    assert ("format: html" in ($parts.header | lines))
    assert ("bibliography: references.json" in ($parts.header | lines))
    let marker = "\u{3010}\u{5f15}\u{7528}\u{3011}"
    assert equal ($parts.body | split row $marker | length) 2
    let sentence = $parts.body | lines | where $marker in $it | first
    let id = 'r[a-z2-7]{25}[aeimquy4]'
    let sample = $guide | parse --regex ('\[\[cite:(?<id>' + $id + ')--\x{9752}\x{6728}2024\]\]') | first
    assert (($sentence | str replace $marker $"[@($sample.id)]") in $guide)

    let examples = read-text docs/writing-ja.md | parse --regex '(?s)\x60{3}markdown\n(?<example>.*?)\n\x60{3}'
    let labeled = $examples | where example =~ scrinium\.lua
    assert equal ($labeled | length) 1
    let block = quarto ($labeled | first | get example)
    assert ("bibliography: references.json" in ($block.header | lines))
    assert ("filters:\n  - scrinium.lua\n" in $block.header)
    let sites = $block.body | parse --regex ('@\{(?<id>' + $id + ')--(?<label>[^}\s]+)\}')
    assert equal ($sites | length) 2
    assert equal ($sites.id | uniq | length) 1
    assert equal ($sites.label | uniq | length) 2
}

# Internal notes still receive the link and image checks below.
def check-yomiyasu-scope []: nothing -> nothing {
    let paths = nu --no-config-file scripts/qa/yomiyasu.nu --list | lines | str replace --all \ /
    for file in [README.md AGENTS.md docs/README.md docs/development-ja.md] {
        assert ($file in $paths) $"Missing public document in yomiyasu: ($file)"
    }
    assert ($paths | all {|path| not ($path | str starts-with docs/internal/) }) "Internal notes must be excluded from yomiyasu"
}

# Decode every local image eligible under the shared policy, including unlinked files.
def check-images []: nothing -> nothing {
    let policy = try {
        open qa/policy.toml | get documentation
    } catch {|err|
        error make $err.raw
    }
    let files = git ls-files -z --cached --others --exclude-standard -- ...$policy.image_roots | complete
    if $files.exit_code != 0 { error make --unspanned $files.stderr }
    let paths = $files.stdout | split row (char nul) | where (document-kind $it $policy) in $policy.image_extensions
    cargo run --quiet --locked -p scrinium-qa --bin qa-tool -- images ...$paths
}

def main []: nothing -> nothing {
    let root = $env.FILE_PWD | path dirname --num-levels 2
    try { cd $root } catch {|err| error make $err.raw }
    let demo = scan "## PDF / Notes\n~~~md\n## Example\n[demo](removed.md)\n~~~\n\u{60}[demo](gone.md)\u{60} [read](#pdf--notes) ![view](view.png)\n[site](https://example.com)\n## PDF / Notes\n"
    assert equal $demo.headings [pdf--notes pdf--notes-1]
    assert equal $demo.links [
        {line: 6, ref: "#pdf--notes"}
        {line: 6, ref: view.png}
    ]
    let guide = $root | path join README.md
    let origin = {
        file: $guide
        root: $root
        pages: ({} | insert $guide $demo)
    }
    check-link $origin {line: 6, ref: "README.md?view=1#pdf--notes"}
    assert error { check-link $origin {line: 6 ref: "?view=1#missing"} }
    check-link $origin {line: 6, ref: "Cargo.toml#L1"}
    assert error { check-link $origin {line: 6 ref: "Cargo.toml#L0"} }
    for item in [AGENTS.md docs/performance-ja.md] {
        let text = read-text $item
        for term in [perf:manuscripts perf:standard perf:weekly PERF_RESULT baselines.json] {
            assert ($term in $text) $"Missing ($term) in ($item)"
        }
    }
    for item in [README.md docs/README.md docs/development-ja.md] {
        assert ('performance-ja.md' in (read-text $item)) $"Missing performance link in ($item)"
    }
    assert error { quarto "---\nformat: html\n" }
    assert error { quarto "text\n---\nformat: html\n---\nbody" }
    check-yomiyasu-scope
    check-example
    check-images
    let files = [
        README.md
        AGENTS.md
        ...(glob docs/**/*.md)
        ...(glob experiments/**/README.md)
    ]
    let pages = $files | path expand | reduce --fold {} {|file, index|
        $index | insert $file (scan (read-text $file))
    }
    let count = $pages | items {|file, page|
        for link in $page.links { check-link {file: $file, root: $root, pages: $pages} $link }
        $page.links | length
    } | math sum
    print $"Documentation: ($files | length) files, ($count) links, tutorial and labeled citations passed."
}
