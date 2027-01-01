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
            $fence = $start.0.fence
            continue
        }
        if $line =~ '^#{1,6}\s+' {
            let title = $line | str replace --regex '^#+\s+' '' | str trim | str lowercase
            let base = $title | str replace --all --regex '[^\w -]' '' | str replace --all ' ' '-'
            mut slug = $base
            mut suffix = 0
            while $slug in $headings {
                $suffix += 1
                $slug = $"($base)-($suffix)"
            }
            $headings = $headings | append $slug
        }
        if $line !~ '\]\(' { continue }
        let text = $line | str replace --all --regex '\x60[^\x60]*\x60' ''
        for link in ($text | parse --regex '\]\((?<ref>[^\s)]+)') {
            if $link.ref !~ '^(?:[a-zA-Z][\w+.-]*:|//)' {
                $links = $links | append {line: ($row.index + 1), ref: $link.ref}
            }
        }
    }
    {headings: $headings, links: $links}
}

def check-link [
    file: path
    link: record
    root: path
    pages: record
]: nothing -> nothing {
    let context = $"($file):($link.line): ($link.ref)"
    let parts = $link.ref | split row '#' --number 2
    let relative = $parts.0 | split row '?' | first | url decode
    let target = if $relative == "" {
        $file
    } else {
        $file | path dirname | path join $relative | path expand
    }
    if not ($target | str starts-with ($root + (char path_sep))) or not ($target | path exists) {
        error make --unspanned $"Missing or out-of-tree link: ($context)"
    }
    let fragment = $parts.1? | default '' | url decode
    if $fragment != "" and ($target | str ends-with '.md') {
        let page = $pages | get --optional $target | default { scan (open --raw $target) }
        if $fragment not-in $page.headings { error make --unspanned $"Unknown heading: ($context)" }
    } else if $fragment =~ '^L\d+$' {
        let number = $fragment | str substring 1.. | into int
        if $number < 1 or $number > (open --raw $target | lines | length) {
            error make --unspanned $"Source line outside file: ($context)"
        }
    }
    if ($target | str ends-with '.png') and (open --raw $target | first 8) != 0x[89 50 4e 47 0d 0a 1a 0a] {
        error make --unspanned $"Invalid PNG signature: ($context)"
    }
}

def check-example []: nothing -> nothing {
    let guide = open --raw docs/getting-started-ja.md
    let bib = open --raw examples/getting-started/forest.bib
    let draft = open --raw examples/getting-started/forest.qmd
    assert (
        '../examples/getting-started/forest.bib' in (open --raw docs/installation-ja.md)
    )
    assert ('../examples/getting-started/forest.bib' in $guide)
    assert ('../examples/getting-started/forest.qmd' in $guide)
    assert ($bib =~ '(?s)^@article\{Aoki2024,.*\n\}\s*$')
    for field in [author title journal year] {
        assert ($bib =~ ('(?m)^\s*' + $field + '\s*=\s*\{[^{}]+\}'))
    }
    let parts = $draft | split row "---\n" --number 3
    assert equal $parts.0 ""
    assert ("format: html" in ($parts.1 | lines))
    assert ("bibliography: references.json" in ($parts.1 | lines))
    let marker = "\u{3010}\u{5f15}\u{7528}\u{3011}"
    assert equal ($parts.2 | split row $marker | length) 2
    let sentence = $parts.2 | lines | where $marker in $it | first
    let id = 'r[a-z2-7]{25}[aeimquy4]'
    let sample = $guide | parse --regex ('\[\[cite:(?<id>' + $id + ')--\x{9752}\x{6728}2024\]\]') | first
    assert (($sentence | str replace $marker $"[@($sample.id)]") in $guide)

    let examples = open --raw docs/writing-ja.md | parse --regex '(?s)\x60{3}markdown\n(?<example>.*?)\n\x60{3}'
    let labeled = $examples | where example =~ 'scrinium\.lua'
    assert equal ($labeled | length) 1
    let block = $labeled.0.example | split row "---\n" --number 3
    assert ("bibliography: references.json" in ($block.1 | lines))
    assert ("filters:\n  - scrinium.lua\n" in $block.1)
    let sites = $block.2 | parse --regex ('@\{(?<id>' + $id + ')--(?<label>[^}\s]+)\}')
    assert equal ($sites | length) 2
    assert equal $sites.0.id $sites.1.id
    assert ($sites.0.label != $sites.1.label)
}

def main []: nothing -> nothing {
    let root = $env.FILE_PWD | path dirname --num-levels 2
    cd $root
    let demo = scan "## PDF / Notes\n~~~md\n## Example\n[demo](removed.md)\n~~~\n\u{60}[demo](gone.md)\u{60} [read](#pdf--notes) ![view](view.png)\n[site](https://example.com)\n## PDF / Notes\n"
    assert equal $demo.headings [pdf--notes pdf--notes-1]
    assert equal $demo.links [
        {line: 6, ref: "#pdf--notes"}
        {line: 6, ref: "view.png"}
    ]
    for item in [AGENTS.md docs/performance-ja.md] {
        let text = open --raw $item
        for term in [perf:manuscripts perf:standard perf:weekly PERF_RESULT baselines.json] {
            assert ($term in $text) $"Missing ($term) in ($item)"
        }
    }
    for item in [README.md docs/README.md docs/development-ja.md] {
        assert ('performance-ja.md' in (open --raw $item)) $"Missing performance link in ($item)"
    }
    check-example
    let files = [
        README.md
        AGENTS.md
        ...(glob docs/**/*.md)
        ...(glob experiments/**/README.md)
    ]
    let pages = $files | path expand | reduce --fold {} {|file, index|
        $index | insert $file (scan (open --raw $file))
    }
    mut count = 0
    for file in ($pages | columns) {
        let page = $pages | get $file
        for link in $page.links { check-link $file $link $root $pages }
        $count += ($page.links | length)
    }
    print $"Documentation: ($files | length) files, ($count) links, tutorial and labeled citations passed."
}
