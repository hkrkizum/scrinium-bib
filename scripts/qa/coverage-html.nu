# In a sorted set, consecutive line numbers have the same offset from their index.
def links [url: string]: list<int> -> string {
    let missed = $in
    if ($missed | is-empty) { return '-' }
    if ($missed | first) < 1 or ($missed | uniq | sort) != $missed {
        error make --unspanned 'Invalid missed lines'
    }
    $missed | enumerate | group-by {|row| $row.item - $row.index } | values | each {|run|
        let start = $run.item | first
        let end = $run.item | last
        if $start == $end {
            $'<a href="($url)#L($start)">($start)</a>'
        } else {
            $'<a href="($url)#L($start)-L($end)">($start)-($end)</a>'
        }
    } | str join ' '
}

# Offline artifact. Only source links require a network connection.
export def html-report [sha: string, files: table]: nothing -> string {
    if $sha !~ '^([0-9a-f]{40}|[0-9a-f]{64})$' or ($files | is-empty) {
        error make --unspanned 'Invalid coverage revision or file count'
    }
    let base = $"https://github.com/hkrkizum/scrinium-bib/blob/($sha)"
    let sections = $files | group-by package --to-table | each {|group|
        let rows = $group.items | each {|file|
            if $file.path !~ '^crates/[a-z0-9_-]+/src/([A-Za-z0-9_-]+/)*[A-Za-z0-9_-]+\.rs$' or not ($file.path | str starts-with $"crates/($group.package)/src/") {
                error make --unspanned 'Invalid coverage source path'
            }
            if ($file.covered | describe) != int or ($file.count | describe) != int or $file.covered < 0 or ($file.missed | length) != ($file.count - $file.covered) {
                error make --unspanned 'Invalid coverage counts'
            }
            let missing = $file.missed | links $"($base)/($file.path)"
            let label = if $file.count == 0 { 'No measurable lines' } else { $"($file.covered) / ($file.count)" }
            $"<tr><td>($file.path)</td><td>($label)</td><td>($missing)</td></tr>"
        } | str join (char nl)
        let total = $"($group.items.covered | math sum) / ($group.items.count | math sum)"
        $"<details><summary>($group.package) - ($total) lines covered</summary><table><thead><tr><th>File</th><th>Covered</th><th>Missed lines</th></tr></thead><tbody>($rows)</tbody></table></details>"
    } | str join (char nl)
    '<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Scrinium Bib | Rust coverage</title>
<style>body{font:15px/1.6 system-ui;margin:2rem;color:#17375e}summary{padding:.4rem;cursor:pointer;background:#eff5fb;font-weight:bold}details{margin:.4rem 0}table{width:100%;border-collapse:collapse}th,td{text-align:left;padding:.5rem;vertical-align:top;border-bottom:1px solid #ddd}td:first-child{overflow-wrap:anywhere;width:40%}td:nth-child(2),a{white-space:nowrap}a{color:#00468b}</style>
<h1>Rust line coverage (Linux)</h1><p>Open a package to inspect files. Missed lines link to GitHub at commit <code>' + $"($sha)</code>.</p>($sections)</html>"
}
