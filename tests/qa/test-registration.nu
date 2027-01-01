use std/assert
use ../../scripts/qa/registration.nu [check-suites check-table]

def main []: nothing -> nothing {
    let policy = open qa/policy.toml
    let tasks = (open mise.toml).tasks
    let manual = open --raw docs/qa-ja.md
    check-table $manual $policy.check
    assert error { check-table ($manual | str replace -a 'qa:docs' 'other') $policy.check }
    assert error { check-table $manual ($policy.check | drop) }
    let paths = git ls-files --cached --others --exclude-standard -z -- tests crates | split row (char nul) | compact --empty
    check-suites $paths $tasks $policy
    for extra in [
        tests/qa/test-missing.nu
        tests/deeper/new/test.nu
        crates/new/Cargo.toml
        crates/nonstandard/Cargo.toml
        crates/another/tests/new.py
    ] {
        assert error { check-suites ($paths | append $extra) $tasks $policy }
    }
    let table = open qa/relocations.tsv
    assert equal ($table.source | uniq | length) 98
    assert equal ($table | length) 98
    for row in $table {
        assert (($row.target | path type) == file) $"Missing target: ($row.target)"
        assert ($row.check in ($policy.check.id | append $policy.performance.separate))
    }
    print "Checked installed test suites, 98 paths and the QA manual."
}
