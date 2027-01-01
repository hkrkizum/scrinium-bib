use std/assert
use ../../scripts/ci/scope.nu [document-kind select-scope parse-diff]

def commit []: nothing -> string {
    try {
        git add --all
        git commit --quiet --message snapshot
        git rev-parse HEAD | str trim
    } catch {|err| error make --unspanned $"Cannot snapshot scope fixture: ($err.msg)" }
}

def classify [before: string, after: string]: nothing -> string {
    select-scope {event: push ref: refs/heads/main base: $before target: $after} | get scope
}

def exercise [policy: record]: nothing -> nothing {
    let repository = git init --quiet --object-format=sha256 --initial-branch=main | complete
    assert equal $repository.exit_code 0 $repository.stderr
    try {
        git config user.name Tester
        git config user.email test@example.invalid
        mkdir qa docs/internal/images
        $policy | to toml | save qa/policy.toml
        'guide' | save README.md
        'lock' | save Cargo.lock
        let base = commit
        'revision' | save --force README.md
        'instructions' | save AGENTS.md
        'new guide' | save "docs/a b\nc.md"
        'review' | save docs/internal/report.md
        0x[89504e470d0a1a0a0000000d4948445200000001000000010804000000b51c0c020000000b4944415478da6364f80f00010501012718e3660000000049454e44ae426082] | save docs/internal/images/guide.png
        let guides = commit
        assert equal (classify $base $guides) fast
        let pr = {
            event: pull_request
            ref: refs/pull/7/merge
            base: $base
            target: $guides
        }
        let plan = select-scope $pr
        assert equal $plan.scope fast
        assert equal $plan.count 5
        assert equal (classify $guides $guides) full
        for fields in [
            {event: workflow_dispatch}
            {event: merge_group}
            {event: push, ref: refs/tags/v1.0.0}
            {event: push, ref: refs/heads/test}
            {target: unknown}
            {base: ''}
            {base: '--stat'}
            {
                base: ('' | fill --character 0 --width 64)
            }
            {
                base: ('' | fill --character f --width 40)
            }
        ] {
            assert equal (select-scope ($pr | merge $fields)).scope full
        }
        mv docs/internal/report.md docs/report.md
        rm "docs/a b\nc.md"
        let moved = commit
        assert equal (classify $guides $moved) fast
        mv Cargo.lock docs/elsewhere.md
        let crossed = commit
        assert equal (classify $moved $crossed) full
        'again' | save --force README.md
        let last = commit
        assert equal (classify $crossed $last) fast
        assert equal (classify $base $last) full
        assert equal (select-scope ($pr | merge {target: $last})).scope full
        let script = $env.SCOPE_SCRIPT
        assert equal (nu --no-config-file $script local $base HEAD | str trim) full
        assert equal (nu --no-config-file $script local $crossed HEAD | str trim) fast
        assert equal (nu --no-config-file $script local missing HEAD | str trim) full
        assert equal (nu --no-config-file $script local | str trim) full
        assert equal (nu --no-config-file $script local $crossed | str trim) fast
        assert (
            (nu --no-config-file $script local $crossed HEAD extra | complete).exit_code != 0
        )
        let link = try {
            chmod +x README.md
            let executable = commit
            assert equal (classify $last $executable) full
            chmod -x README.md
            let repaired = commit
            assert equal (classify $executable $repaired) full
            ln -s ../README.md docs/link.md
            let linked = commit
            assert equal (classify $repaired $linked) full
            $linked
        } catch {|err| error make --unspanned $"Scope mode and symlink checks failed: ($err.rendered)" }
        0x[61620063] | save --raw docs/invalid.md
        let binary = commit
        assert equal (classify $link $binary) full
        'valid text' | save --raw --force docs/invalid.md
        let text = commit
        assert equal (classify $binary $text) full
        'bad image' | save docs/internal/images/invalid.png
        let bad = commit
        assert equal (classify $text $bad) full
        'docs code' | save docs/code.py
        let violation = commit
        assert equal (classify $bad $violation) full
        rm docs/code.py
        let fixed = commit
        assert equal (classify $violation $fixed) full
        $policy | upsert ci.enable_fast false | to toml | save --force qa/policy.toml
        let disabled = commit
        assert equal (classify $fixed $disabled) full
        'new' | save --force README.md
        assert equal (classify $disabled (commit)) full
        'broken' | save --force qa/policy.toml
        let invalid = commit
        'last' | save --force README.md
        assert equal (classify $invalid (commit)) full
        $policy | upsert ci.enable_fast 'true' | to toml | save --force qa/policy.toml
        let string_flag = commit
        'changed' | save --force README.md
        assert equal (classify $string_flag (commit)) full
        let shallow = $env.PWD | path join shallow
        git clone --quiet --depth 1 $"file://($env.PWD)" $shallow
        cd $shallow
        assert equal (classify $base (git rev-parse HEAD | str trim)) full
    } catch {|err| error make --unspanned $"Scope fixture failed: ($err.rendered)" }
}

def main []: nothing -> nothing {
    let tmp = mktemp --directory | str trim
    let original = $env.PWD
    $env.SCOPE_SCRIPT = ('scripts/ci/scope.nu' | path expand)
    try {
        let policy = open qa/policy.toml
        for path in [
            docs-old/guide.md
            docs/images-not/a.png
            docs/root.png
            docs/guide.py
            docs/guide.qmd
            docs/raw.json
            docs/examples/forest.bib
            examples/getting-started/forest.bib
            tests/README.md
            experiments/README.md
            scripts/README.md
            crates/x/README.md
            README.md/other
            README.md.bak
            docs/../Cargo.md
            unknown
            qa/policy.toml
            .github/workflows/build.yml
            crates/scrinium-bib/src/main.rs
            Cargo.lock
        ] {
            assert equal (document-kind $path $policy.documentation) '' $path
        }
        for path in [README.md AGENTS.md docs/user.md docs/internal/reviews/test.md] {
            assert equal (document-kind $path $policy.documentation) text
        }
        for ext in [jpg jpeg png webp] {
            assert equal (document-kind $"docs/images/test.($ext)" $policy.documentation) $ext
        }
        let separator = char nul
        for raw in [
            unknown
            $":100644 100644 a b R100($separator)docs/old.md($separator)"
            $"x($separator)docs/name.md"
        ] {
            assert error { parse-diff $raw }
        }
        for key in ($env | columns | where $it starts-with GIT_) { hide-env $key }
        load-env {GIT_CONFIG_GLOBAL: /dev/null GIT_CONFIG_NOSYSTEM: '1' GIT_ALLOW_PROTOCOL: file}
        cd $tmp
        exercise $policy
    } finally {
        cd $original
        rm --recursive $tmp
    }
    print "CI changeset checks passed"
}
