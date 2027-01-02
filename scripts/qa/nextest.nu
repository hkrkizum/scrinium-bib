# Nextest binary IDs include the package and target. Compare individual cases
# so that a duplicate or a skipped case cannot hide missing coverage.
export def check-execution [
    suites: record # The rust-suites returned by nextest list
    report: string # The fresh JUnit report from nextest run
    --include-ignored # Product checks run ignored tests as well
]: nothing -> nothing {
    let document = try {
        $report | from xml
    } catch {|err|
        error make $err.raw
    }
    let expected = $suites | transpose target suite | each {|entry|
        if $entry.suite.status != listed { error make --unspanned $"Nextest did not list ($entry.target)" }
        # A filter mismatch must not redefine the expected set.
        $entry.suite.testcases | transpose name test | where $include_ignored or not $it.test.ignored | each {|case|
            {target: $entry.target, name: $case.name}
        }
    } | flatten | sort-by target name
    let executed = $document.content | where tag == testsuite | each {|suite|
        $suite.content | where tag == testcase | each {|case|
            if ($case.content | any {|node| $node.tag == skipped }) { error make --unspanned $"Skipped test: ($suite.attributes.name) ($case.attributes.name)" }
            {target: $suite.attributes.name, name: $case.attributes.name}
        }
    } | flatten | sort-by target name
    if ($expected | is-empty) or $expected != $executed {
        let missing = $expected | where $it not-in $executed | first 3
        let extra = $executed | where $it not-in $expected | first 3
        error make --unspanned $"Nextest execution differs from discovery. Expected ($expected | length), ran ($executed | length), missing ($missing | to json --raw), extra ($extra | to json --raw)"
    }
    print $"Verified ($executed | length) tests across ($executed.target | uniq | length) nextest targets."
}

# A coverage consumer needs precisely the executables whose tests just passed.
export def verified-suites [...args: string]: nothing -> record {
    if ($args | last 2) != ['--no-tests' fail] { error make --unspanned "Expected --no-tests fail" }
    # Keep ordinary runs reproducible and allow the scheduled sweep to vary.
    if $env.PROPTEST_RNG_SEED? == null { $env.PROPTEST_RNG_SEED = '83' }
    let selection = $args | drop 2
    let tmp = mktemp --directory
    try {
        let config = $tmp | path join nextest.toml
        let report = $tmp | path join junit.xml
        {
            profile: {
                scrinium: {
                    junit: {path: $report}
                }
            }
        } | to toml | save --raw $config
        let shared = ['--config-file' $config '--profile' scrinium ...$selection]
        let discovery = cargo nextest list --message-format json ...$shared | from json
        cargo nextest run ...$shared --no-tests fail
        check-execution $discovery.rust-suites (open --raw $report) --include-ignored=('--run-ignored' in $selection)
        $discovery.rust-suites
    } finally { rm --recursive $tmp }
}

def main [
    ...args: string # Locked nextest selection followed by --no-tests fail
]: nothing -> nothing {
    let discovered = verified-suites ...$args
    print $"Discovery included ($discovered | columns | length) targets including empty and ignored suites."
}
