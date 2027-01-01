# The migration ledger is independent from the runner's emitted results.
def main []: nothing -> nothing {
    try {
        let rows = (open tests/qa/scenarios.toml).scenario
        let suites = $rows | get suite | uniq
        if $suites != [library manuscripts] { error make --unspanned "Unexpected GUI suites" }
        if ($rows | get id | uniq | length) != 30 or ($rows | length) != 30 {
            error make --unspanned "Missing or duplicate legacy check"
        }
        for row in $rows {
            if not ($row.id | str starts-with $"($row.suite).") or ($row.observation | is-empty) {
                error make --unspanned $"Incomplete check: ($row.id)"
            }
            if ($row.source | path exists) and not ((open --raw $row.source) | str contains $"def ($row.function)\(") {
                error make --unspanned $"Missing source: ($row.function)"
            }
        }
        print $"Verified ($rows | length) legacy observations"
    } catch {|err| error make --unspanned $err.msg }
}
