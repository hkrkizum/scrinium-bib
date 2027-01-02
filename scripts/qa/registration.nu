# Only the order of whole package selectors may vary. Reject filters, positional
# arguments, skipped targets and options that bypass execution.
def check-packages [line: string, rule: record]: nothing -> nothing {
    let workspace = $rule.task == qa:test:core
    let flag = if $workspace { '--exclude' } else { '-p' }
    let start = [nu '--no-config-file' scripts/qa/nextest.nu '--' '--locked'] | append (if $workspace { ['--workspace'] } else { [] })
    let targets = if $rule.task == product:check { ['--all-targets' '--run-ignored' all] } else { [] }
    let end = $targets | append ['--ignore-default-filter' '--no-tests' fail]
    let args = $line | split row ' '
    let selectors = $args | skip ($start | length) | drop ($end | length) | chunks 2 | each {|pair| $pair | str join ' ' } | sort
    let expected = $rule.names | each {|name| $"($flag) ($name)" } | sort
    if ($args | first ($start | length)) != $start or ($args | last ($end | length)) != $end or $selectors != $expected {
        error make --unspanned $"Invalid nextest selection in ($rule.task): ($line)"
    }
}

# Compare actual registered commands and discovered suites, not just names in a policy.
export def check-suites [paths: list<string>, config: record]: nothing -> nothing {
    let manifest = try { open Cargo.toml } catch {|err| error make $err.raw }
    let root = $manifest.workspace.members | each {|dir| $"($dir)/Cargo.toml" }
    let scheduled = $config.policy.check | where scope in [fast full] | each {|row|
        let command = $config.tasks | get --optional $row.task
        if $command == null { error make --unspanned $"Missing task ($row.task)" }
        [$command.run?] | compact | flatten | each {|line| {task: $row.task, command: $line} }
    } | flatten
    let manifests = $paths | where $it ends-with /Cargo.toml
    for path in $root {
        if $path not-in $manifests { error make --unspanned $"Missing workspace member ($path)" }
    }
    let qa = [scrinium-e2e scrinium-qa]
    let defaults = $manifest.workspace.default-members
    let product = $manifest.workspace.members | where $it not-in $defaults | path basename
    if not ($qa | all {|name| $"crates/($name)" in $defaults and $"crates/($name)" in $manifest.workspace.members }) {
        error make --unspanned 'Missing QA workspace members'
    }
    let direct = $scheduled | where command =~ '\b(cargo\s+nextest|nextest\.nu)\b'
    for rule in [
        {task: 'qa:automation:rust', names: $qa}
        {task: 'product:check', names: $product}
        {
            task: 'qa:test:core'
            names: [...$qa ...$product]
        }
    ] {
        let runs = $direct | where task == $rule.task
        if ($runs | length) != 1 { error make --unspanned $"Missing or repeated nextest run for ($rule.task)" }
        check-packages ($runs.command | first) $rule
    }
    let docs = $scheduled | where command =~ \bcargo\s+test\b
    if $docs != [
        {task: 'qa:test:core', command: 'cargo test --locked --doc'}
        {
            task: 'product:check'
            command: 'cargo test --locked -p reference-runtime --doc'
        }
    ] {
        error make --unspanned 'Expected all core and runtime doctests'
    }
    let experiments = $manifests | where $it not-in $root | each {|path| $"nu --no-config-file scripts/qa/nextest.nu -- --locked --manifest-path ($path) --ignore-default-filter --no-tests fail" } | sort
    let actual = $direct | where task == compare:check | get command | sort
    if $actual != $experiments or ($direct | length) != 3 + ($experiments | length) {
        error make --unspanned 'Unexpected nextest run or unregistered comparison manifest'
    }
    # Count direct suite invocations. A path in a comment, echo or prefix
    # cannot stand in for a command that executes that suite.
    let calls = try {
        [
            ...$scheduled.command
            ...(open --raw scripts/qa/architecture.nu | lines)
            ...(open --raw tests/distribution/test-dist.nu | lines)
        ] | str trim
    } catch {|err| error make $err.raw }
    for path in $paths {
        if $path =~ '(?i)^crates/pdf-compare/.*\.py$' { error make --unspanned $"PDF comparison must use Rust: ($path)" }
        let argv = if $path =~ '^tests/(.*/)?test[^/]*\.nu$' {
            [nu '--no-config-file' $path]
        } else if $path =~ '^(tests/|crates/[^/]+/tests/|crates/reference-runtime/test_).*\.py$' {
            [
                python3
                '-B'
                $path
            ]
        } else {
            continue
        }
        let command = $argv | str join ' '
        if ($calls | where $it == $command | length) != 1 {
            error make --unspanned $"Expected one invocation of ($path)"
        }
    }
}

# Verify that every documented scope, ID and runner appears in the same order.
export def check-table [manual: string, rows: table]: nothing -> nothing {
    let actual = $manual | parse --regex '(?m)^\| (fast|full|external|package) \| \x60([^\x60]+)\x60 \| ([^ |]+) \|' | each {|row| $row | values | str join ' ' }
    let expected = $rows | each {|row| $"($row.scope) ($row.id) ($row.os)" }
    if ($actual | is-empty) or $actual != $expected { error make --unspanned 'QA manual and policy differ' }
}
