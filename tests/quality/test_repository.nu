use std/assert
use ../../scripts/qa/repository.nu isolate

# Always inspect the fixture's staged tree, never the parent hook's Git index.
def check [script: path, reason?: string]: nothing -> nothing {
    let result = nu --no-config-file $script | complete
    if $reason == null {
        if $result.exit_code != 0 { error make --unspanned $result.stderr }
    } else if $result.exit_code == 0 or $reason not-in $result.stderr {
        error make --unspanned $"Expected rejection for ($reason), got ($result.stdout) ($result.stderr)"
    }
}

def exercise [root: path, temp: path]: nothing -> nothing {
    let script = $root | path join scripts/qa/repository.nu
    try {
        cd $temp
        git init --quiet
        mkdir qa docs/images docs/internal/images tests scripts crates/sample/src .github/workflows
        cp ($root | path join qa/policy.toml) qa/policy.toml
        let header = "path\tmode\tkind\tpurpose\tcaller\ttarget\tretire\timports\n"
        let one = "tests/one.py\t100644\tmigration\tfixture\tmise.toml\tRust\tparity\ttests/two.py\n"
        let two = "tests/two.py\t100644\tmigration\tfixture\tmise.toml\tRust\tparity\t-\n"
        ($header + $one + $two) | save --raw qa/python.tsv
        "def later():\n    import two\n" | save --raw tests/one.py
        "def two():\n    return 2\n" | save --raw tests/two.py
        'guide' | save --raw README.md
        'rules' | save --raw AGENTS.md
        'text' | save --raw docs/page.md
        cp ($root | path join docs/images/start-page.png) docs/images/real.png
        git add --all
        git -c user.name=QA -c user.email=qa@example.invalid -c commit.gpgsign=false -c core.hooksPath=/dev/null commit -q -m fixture
        check $script
        let tree = git write-tree | str trim
        let paths = git ls-files | lines
        isolate {tree: $tree, paths: $paths, policy: (open qa/policy.toml).documentation} {
        assert not ("README.md" | path exists)
        assert not ("AGENTS.md" | path exists)
        assert not ("docs" | path exists)
        assert ("tests/one.py" | path exists)
        "temporary" | save --raw --force tests/one.py
    }
        assert equal (open --raw docs/page.md) "text"
        assert ((open --raw tests/one.py) =~ "import two")

        for name in [
            docs/data.json
            docs/example.qmd
            docs/case.py
            docs/image.png
            docs/images-not/view.png
            docs/report.html
            docs/page.MD
        ] {
            mkdir ($name | path dirname)
            'wrong placement' | save --raw --force $name
            git add -- $name
            check $script "Invalid documentation path"
            git restore --staged -- $name
        }
        for mode in ['100755' '120000' '160000'] {
            let object = if $mode == '160000' { git rev-parse HEAD } else { git rev-parse HEAD:docs/page.md }
            git update-index --add --cacheinfo $"($mode),($object),docs/page.md"
            check $script "Invalid documentation mode"
            git restore --staged -- docs/page.md
        }
        for case in [
            {
                name: docs/page.md
                bytes: 0x[fffe]
            }
            {
                name: README.md
                bytes: 0x[414200]
            }
            {
                name: docs/images/real.png
                bytes: 0x[89504e470d0a1a0a]
            }
            {
                name: docs/internal/images/fake.jpg
                bytes: 0x[89504e47]
            }
            {
                name: docs/images/fake.webp
                bytes: 0x[52494646]
            }
        ] {
            $case.bytes | save --raw --force $case.name
            git add -- $case.name
            check $script "Invalid documentation content"
            git restore --staged -- $case.name
        }
        # Bad working files above must not shadow the valid staged content.
        check $script
        for pair in [
            [
                crates/sample/src/lib.rs
                'const X: &str = include_str!("../../../docs/page.md");'
            ]
            [
                crates/sample/src/lib.rs
                'const X: &[u8] = include_bytes!("../../../docs/images/real.png");'
            ]
            [crates/sample/build.rs 'std::fs::read("../README.md")']
            [crates/sample/Cargo.toml 'readme = "../../README.md"']
            [flake.nix 'builtins.readFile ./docs/page.md']
            [dist-workspace.toml 'include = ["docs/page.md"]']
            [scripts/build.nu 'cp docs/page.md target/']
            [tests/test-one.nu 'open AGENTS.md']
        ] {
            let path = $pair | first
            $pair | last | save --raw --force $path
            git add -- $path
            check $script "Forbidden documentation input"
            git restore --staged -- $path
        }
        'print(1)' | save --raw tests/extra.py
        git add tests/extra.py
        check $script "Unregistered Python"
        let head = nu --no-config-file $script --commit HEAD | complete
        assert equal $head.exit_code 0 $head.stderr
        git restore --staged -- tests/extra.py
        '#!/usr/bin/env python3' | save --raw scripts/disguised
        git add --chmod=+x scripts/disguised
        check $script "Unregistered Python"
        git restore --staged -- scripts/disguised
        for path in [mise.toml .github/workflows/build.yml scripts/build.nu] {
            'run: python3 -c "print(1)"' | save --raw --force $path
            git add -- $path
            check $script "Unexpected Python invocation"
            git restore --staged -- $path
        }
        git update-index --chmod=+x tests/one.py
        check $script "Python mode mismatch"
        git restore --staged -- tests/one.py
        "def entry():\n    from one import later\n" | save --raw --force tests/two.py
        git add tests/two.py
        check $script "New Python dependency"
        ($header + $one + ($two | str replace "\t-\n" "\ttests/one.py\n")) | save --raw --force qa/python.tsv
        git add qa/python.tsv
        check $script "Python dependency cycle"
        git restore --staged -- qa/python.tsv
        git restore --staged -- tests/two.py
        git update-index --force-remove tests/one.py
        check $script "Stale Python registration"
    } catch {|err| error make $err.raw }
}

def main []: nothing -> nothing {
    let root = $env.FILE_PWD | path dirname --num-levels 2
    let temp = mktemp --directory
    try {
        hide-env --ignore-errors GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_COMMON_DIR GIT_OBJECT_DIRECTORY GIT_ALTERNATE_OBJECT_DIRECTORIES
        $env.GITHUB_ACTIONS = 'false'
        $env.GIT_CONFIG_GLOBAL = '/dev/null'
        $env.GIT_CONFIG_NOSYSTEM = '1'
        exercise $root $temp
    } finally {
        rm --recursive --force $temp
    }
    print "Repository policy: index, commit, mode, content, inputs and Python regressions passed."
}
