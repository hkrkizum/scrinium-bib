# Compare actual registered commands and discovered suites, not just names in a policy.
export def check-suites [paths: list<string>, config: record]: nothing -> nothing {
    let manifest = try { open Cargo.toml } catch {|err| error make $err.raw }
    let root = $manifest.workspace.members | each {|dir| $"($dir)/Cargo.toml" }
    let commands = $config.policy.check | where scope in [fast full] | each {|row|
        let command = $config.tasks | get --optional $row.task
        if $command == null { error make --unspanned $"Missing task ($row.task)" }
        $command.run? | default []
    } | flatten | str join (char nl)
    let manifests = $paths | where $it ends-with /Cargo.toml
    for path in $root {
        if $path not-in $manifests { error make --unspanned $"Missing workspace member ($path)" }
    }
    let direct = $commands | lines | where $it starts-with 'cargo nextest run'
    if not ($direct | any {|line| '--workspace' in $line }) { error make --unspanned 'Workspace tests missing' }
    for path in ($manifests | where $it not-in $root) {
        if not ($direct | any {|line| $path in $line }) { error make --unspanned $"Unregistered manifest ($path)" }
    }
    let called = try {
        [
            ...(open --raw scripts/qa/architecture.nu | lines)
            ...(open --raw tests/distribution/test-dist.nu | lines)
        ] | str join (char nl)
    } catch {|err| error make $err.raw }
    for path in $paths {
        if $path =~ '(?i)^crates/pdf-compare/.*\.py$' { error make --unspanned $"PDF comparison must use Rust: ($path)" }
        if $path =~ '^tests/(.*/)?test[^/]*\.nu$|^(tests/|crates/[^/]+/tests/|crates/reference-runtime/test_).*\.py$' and $path not-in $commands and $path not-in $called {
            error make --unspanned $"Unregistered suite ($path)"
        }
        if $path =~ '^crates/scrinium-bib/tests/[^/]+\.rs$' {
            let name = $path | path parse | get stem
            if $"--test ($name)" not-in $commands { error make --unspanned $"Missing desktop target ($name)" }
        }
    }
}

# Verify that every documented scope, ID and runner appears in the same order.
export def check-table [manual: string, rows: table]: nothing -> nothing {
    let actual = $manual | parse --regex '(?m)^\| (fast|full|external|package) \| \x60([^\x60]+)\x60 \| ([^ |]+) \|' | each {|row| $row | values | str join ' ' }
    let expected = $rows | each {|row| $"($row.scope) ($row.id) ($row.os)" }
    if ($actual | is-empty) or $actual != $expected { error make --unspanned 'QA manual and policy differ' }
}
