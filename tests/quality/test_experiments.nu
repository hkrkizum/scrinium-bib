use ../read.nu [read-text]
use std/assert

# Discover per test file, without relying on package markers or sharing imports
# between experiments. This also rejects a single empty suite in a nested tree.
def run-suite [file: path]: nothing -> record {
    let name = $file | path basename
    let folder = $file | path dirname
    let result = python3 -P -s -B -m unittest discover -s $folder -p $name | complete
    if $result.exit_code != 0 {
        error make --unspanned $"($file): ($result.stdout) ($result.stderr)"
    }
    let totals = $result.stderr | parse --regex '(?m)^Ran (?<count>\d+) tests? in '
    if ($totals | length) != 1 { error make --unspanned $"Missing test count: ($file)" }
    let count = $totals | first | get count | into int
    let skipped = $result.stderr | parse --regex 'skipped=(?<count>\d+)' | get count | into int | append 0 | math sum
    if $count <= $skipped { error make --unspanned $"No tests executed: ($file)" }
    {
        file: $file
        passed: ($count - $skipped)
        skipped: $skipped
    }
}

def main []: nothing -> nothing {
    let root = $env.FILE_PWD | path dirname --num-levels 2
    try {
        cd $root
        let experiments = $root | path join experiments
        let suites = glob experiments/**/test_*.py | sort
        assert ($suites | is-not-empty) "No experiment tests found"
        for file in (open qa/docs-migration-77.tsv | where role == test | get target) {
            assert (($file | path expand) in $suites) $"Missing experiment test: ($file)"
        }
        let index = read-text experiments/README.md
        for group in (ls experiments | where type == dir | get name) {
            let name = $group | path basename
            assert (($group | path join README.md) | path exists) $"Missing procedure for ($name)"
            assert ($"($name)/README.md" in $index) $"Missing experiment index entry: ($name)"
        }

        # Run imports outside the repository. The historical benchmark must not
        # open a DB, look up a schema or print timing data during module import.
        cd ($root | path dirname)
        let sort = $experiments | path join sort-0.5 sort_probe.py
        let doc = python3 -I -B -m pydoc $sort | complete
        assert (
            $doc.exit_code == 0 and $doc.stdout =~ 'Help on module sort_probe' and $doc.stdout !~ median=
        )
        $env.OPENBLAS_NUM_THREADS = '1'
        let results = $suites | each {|test| run-suite $test }
        for suite in $results {
            print $"($suite.file): ($suite.passed) passed, ($suite.skipped) skipped"
        }
        let passed = $results.passed | math sum
        print $"Experiment tests: ($passed) passed in ($suites | length) suites."
    } catch {|err| error make $err.raw }
}
