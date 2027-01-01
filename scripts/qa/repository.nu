use ../ci/scope.nu document-kind

# Inspect exactly one immutable tree, including index-only renames and modes.
def git-value [...args: string]: nothing -> string {
    let result = git ...$args | complete
    if $result.exit_code != 0 { error make --unspanned $result.stderr }
    $result.stdout
}

def materialize [input: record, output: path]: nothing -> nothing {
    try {
        mkdir $output
        with-env {GIT_INDEX_FILE: ($output | path join .temporary-index)} {
        git read-tree $input.tree
        let data = ($input.paths | str join (char nul)) + (char nul)
        let result = $data | git checkout-index --prefix $"($output)/" --stdin -z | complete
        if $result.exit_code != 0 { error make --unspanned $result.stderr }
        rm $env.GIT_INDEX_FILE
    }
    } catch {|err| error make $err.raw }
}

def valid-content [path: path, kind: string]: nothing -> bool {
    let data = try {
        open --raw $path | into binary
    } catch {|err|
        error make $err.raw
    }
    match $kind {
        text => {
            ($data | decode utf-8 | encode utf-8) == $data and ($data | bytes index-of 0x[00]) == -1
        }
        png => {
            ($data | bytes starts-with 0x[89504e470d0a1a0a0000000d49484452]) and ($data | bytes index-of 0x[49444154]) >= 0 and ($data | bytes ends-with 0x[0000000049454e44ae426082])
        }
        jpg | jpeg => {
            ($data | bytes starts-with 0x[ffd8ff]) and ($data | bytes index-of 0x[ffda]) >= 0 and ($data | bytes ends-with 0x[ffd9])
        }
        webp => {
            ($data | bytes length) >= 20 and ($data | bytes starts-with 0x[52494646]) and ($data | bytes at 8..14) == 0x[57454250565038] and ($data | bytes at 4..7 | into int --endian little) + 8 == ($data | bytes length)
        }
        _ => false
    }
}

def in-docs [name: string, policy: record]: nothing -> bool {
    $name in $policy.root_files or ($name | str starts-with $policy.root)
}

def check-docs [files: table, policy: record]: nothing -> nothing {
    for name in $policy.root_files {
        if $name not-in $files.name { error make --unspanned $"Missing root document: ($name)" }
    }
    for file in $files {
        if not (in-docs $file.name $policy) { continue }
        let kind = document-kind $file.name $policy
        if $kind == '' { error make --unspanned $"Invalid documentation path: ($file.name)" }
        if $file.mode != $policy.git_mode {
            error make --unspanned $"Invalid documentation mode: ($file.name)"
        }
        if not (valid-content $file.name $kind) {
            error make --unspanned $"Invalid documentation content: ($file.name)"
        }
    }
}

# Include function-local imports and parenthesized from-imports. Resolve sibling
# modules first, then shared modules, including tests/performance and probes.
def imports [name: path, ...paths: string]: nothing -> list<string> {
    let parent = $name | path dirname
    let statements = try { open --raw $name } catch {|err| error make $err.raw } | str replace --all "\\\n" " " | parse --regex '(?m)(?:^|;)[ \t]*(?:from\s+(?<package>[\w.]+)\s+)?import\s+(?<items>\([^)]*\)|[^;#\n]+)'
    mut dependencies = []
    for statement in $statements {
        let package = if $statement.package == null {
            ''
        } else {
            $statement.package | str trim --left --char . | str replace --all . /
        }
        let items = $statement.items | str replace --all --regex '[()]' '' | split row ',' | each {|item|
            let imported = $item | str trim | str replace --regex '\s+as\s+.*' ''
            let member = $imported | str replace --all . /
            if $package == '' { $member } else { $"($package)/($member)" }
        }
        for module in ($items | append $package | compact --empty) {
            let sibling = $"($parent)/($module).py"
            if $sibling in $paths {
                $dependencies ++= [$sibling]
            } else {
                let matches = $paths | where $it ends-with $"/($module).py"
                if ($matches | length) == 1 { $dependencies ++= $matches }
            }
        }
    }
    $dependencies | uniq | sort
}

def cycles []: record -> list<string> {
    let graph = $in
    let cyclic = {|origin|
        mut pending = $graph | get --optional $origin
        if $pending == null { error make --unspanned $"Missing origin: ($origin)" }
        mut visited = []
        while ($pending | is-not-empty) {
            let node = $pending | first
            if $node == $origin { return true }
            $visited ++= [$node]
            let targets = $graph | get --optional $node
            if $targets == null { error make --unspanned $"Missing node: ($node)" }
            $pending = $pending | skip 1 | append $targets | uniq | where $it not-in $visited
        }
        false
    }
    $graph | columns | where $cyclic
}

def check-python [files: table, ledger: table]: nothing -> nothing {
    let paths = $files.name | where $it =~ '(?i)\.py$'
    if ($ledger.path | uniq | length) != ($ledger | length) {
        error make --unspanned "Duplicate Python registration"
    }
    for row in $ledger {
        if $row.path not-in $paths { error make --unspanned $"Stale Python registration: ($row.path)" }
        if $row.kind not-in [migration external product retained] or ($row | values | any {|value| $value | is-empty }) {
            error make --unspanned $"Incomplete Python classification: ($row.path)"
        }
        if $row.kind == retained and $row.purpose not-in [ml-comparison complex-data-analysis] {
            error make --unspanned $"Unexpected Python purpose: ($row.path)"
        }
    }
    mut graph = {}
    for file in $files {
        let name = $file.name
        if $name not-in $paths { continue }
        let rows = $ledger | where path == $name
        if ($rows | is-empty) { error make --unspanned $"Unregistered Python: ($name)" }
        let row = $rows | first
        if $file.mode != ($row.mode | into string) or $file.mode not-in ['100644' '100755'] {
            error make --unspanned $"Python mode mismatch: ($name)"
        }
        let targets = imports $name ...$paths
        let authorized = $row.imports | split row ','
        for dep in $targets {
            if $dep not-in $authorized { error make --unspanned $"New Python dependency: ($name) -> ($dep)" }
        }
        $graph = $graph | insert $name $targets
    }
    let cyclic = $graph | cycles
    if ($cyclic | is-not-empty) { error make --unspanned $"Python dependency cycle: ($cyclic | str join ', ')" }
}

def check-invocations [source: record, ledger: table]: nothing -> nothing {
    let path = $source.path
    let content = $source.text

    # Check dedicated wrappers separately from direct module and script calls.
    let calls = $content | str replace --all --regex '\\\r?\n\s*' ' ' | parse --regex '(?m)\bpython(?:3(?:\.\d+)?)?(?:\.exe)?[ \t]+(?<args>[^\r\n]+)'
    for call in $calls {
        let args = $call.args | str replace --regex '^(?:-[BIPs]+[ \t]+)*' ''
        if $args =~ ^--version\b { continue }
        if $path in [scripts/dev/welcome.nu] and $args =~ "^= try" { continue }
        if $path in [scripts/qa/yomiyasu.nu] and $args =~ ^\$linter\b { continue }
        if $path == tests/quality/test_experiments.nu and $args =~ '^-m (unittest discover|pydoc) ' { continue }
        let target = $args | str replace --regex '["\x27,\s].*$' ''
        if $target in $ledger.path { continue }
        error make --unspanned $"Unexpected Python invocation in ($path): ($target)"
    }
}

def check-inputs [files: table, ledger: table]: nothing -> nothing {
    let validators = [
        tests/quality/test_documentation.nu
        tests/quality/test_repository.nu
        scripts/qa/repository.nu
        tests/qa/test-external.nu
        tests/qa/test-registration.nu
        scripts/ci/scope.nu
        tests/ci/test_scope.nu
        tests/ci/test_cache.nu
    ]
    for file in $files {
        let name = $file.name
        if $name in $validators or $name =~ '^(\.agents/|third_party/)' { continue }
        if $file.mode not-in ['100644' '100755'] { continue }
        if $file.mode == '100755' or $name =~ '^(scripts|tests|\.github)/' {
            let prefix = try { open --raw $name } catch {|err| error make $err.raw } | into binary | first 160 | decode utf-8
            if $name !~ '(?i)\.py$' and $prefix =~ '^#![^\n]*\bpython' {
                error make --unspanned $"Unregistered Python: ($name)"
            }
        }
        if $name !~ '\.(rs|nu|nix|py|toml|nsi|yml|yaml|sh|ps1)$' { continue }
        let text = try { open --raw $name } catch {|err| error make $err.raw } | str replace --all --regex '(?m)^\s*(?:# |//).*' ''
        if $name =~ '(\.nu$|^mise\.toml$|^\.github/.*\.ya?ml$)' {
            check-invocations {path: $name, text: $text} $ledger
        }
        if $name =~ '^(qa/|experiments/|\.github/)' { continue }
        let normalized = $text | str replace --all \ /
        let root_file = $normalized =~ '(?:\.\./)+(?:README|AGENTS)\.md|(?:open|read|include_str!|include_bytes!|cp|copy|readFile|\.join)\s*\(?\s*["\x27]?(?:\./)?(?:README|AGENTS)\.md'
        if $root_file or $normalized =~ '(?:^|[\s/"\x27(])docs(?:/|["\x27])' {
            error make --unspanned $"Forbidden documentation input: ($name)"
        }
    }
}

def inspect [output: path, files: table]: nothing -> record {
    let policy = try {
        open ($output | path join qa/policy.toml) | get documentation
    } catch {|err|
        error make $err.raw
    }
    try {
        cd $output
        if $policy.git_mode != '100644' { error make --unspanned 'Unsafe documentation mode' }
        check-docs $files $policy
        let ledger = open qa/python.tsv
        check-python $files $ledger
        check-inputs $files $ledger
        {
            policy: $policy
            python: ($ledger | length)
        }
    } catch {|err| error make $err.raw }
}

# Materialize only product inputs. Never rename or remove original files.
export def isolate [snapshot: record, verify: closure]: nothing -> nothing {
    let policy = $snapshot.policy
    let temp = mktemp --directory
    let previous = $env.PWD
    try {
        let production = {|name| not (in-docs $name $policy) }
        let product = $snapshot.paths | where $production
        materialize {tree: $snapshot.tree, paths: $product} $temp
        cd $temp
        hide-env --ignore-errors GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_COMMON_DIR GIT_OBJECT_DIRECTORY GIT_ALTERNATE_OBJECT_DIRECTORIES
        for path in ($policy.root_files | append $policy.root) {
            if ($path | path exists) { error make --unspanned $"Document leaked into build: ($path)" }
        }
        do $verify
    } finally {
        cd $previous
        rm --recursive --force $temp
    }
}

def build-products [repository: path]: nothing -> nothing {

    # Match each workspace's dependency cache while building from new source paths.
    let core = $env.CARGO_TARGET_DIR? | default ($repository | path join target) | path expand
    let desktop = $env.CARGO_TARGET_DIR? | default ($repository | path join crates/scrinium-bib/target) | path expand
    try {
        cargo build --target-dir $core --locked --package reference-cli
        cargo build --target-dir $desktop --locked --manifest-path crates/scrinium-bib/Cargo.toml --features library --bin scrinium-bib
        let config = open dist-workspace.toml
        let release = $"v($config.package.version)"
        let plan = dist plan --tag $release --output-format=json | from json
        for target in $config.dist.targets {
            let ext = if $target =~ windows { '.exe' } else { '' }
            let archive = if $ext == "" { "tar.gz" } else { "zip" }
            let name = $"scrinium-bib-($target).($archive)"
            let paths = $plan.artifacts | get --optional $name | get --optional assets.path
            if $"scrinium-bib($ext)" not-in ($paths | default []) {
                error make --unspanned $"Missing product in release plan: ($target)"
            }
        }
    } catch {|err| error make $err.raw }
}

def main [
    --commit: string # Git revision to check instead of the staged tree
    --without-docs # Build the products in a temporary tree with documentation omitted
]: nothing -> nothing {
    let reference = if $commit != null { $commit } else if $env.GITHUB_ACTIONS? == 'true' { 'HEAD' } else { null }
    let tree = if $reference == null {
        git-value write-tree | str trim
    } else {
        (git-value
            rev-parse
            '--verify'
            '--end-of-options'
            $"($reference)^{tree}"
        ) | str trim
    }
    let entries = git-value ls-tree '-r' '-z' $tree | split row (char nul) | compact --empty
    let files = $entries | parse --regex '(?s)^(?<mode>\d{6}) \w+ [a-f0-9]+\t(?<name>.+)$'
    if ($files | is-empty) or ($entries | length) != ($files | length) { error make --unspanned 'Invalid or empty Git tree' }
    let sources = $files | where mode in ['100644' '100755'] | get name
    let temp = mktemp --directory
    let previous = $env.PWD
    try {
        let output = $temp | path join source
        materialize {tree: $tree, paths: $sources} $output
        let summary = inspect $output $files
        let policy = $summary.policy
        print $"Python: ($summary.python) registered files. Modules in cycles: 0."
        if $without_docs {
            isolate {tree: $tree, paths: $sources, policy: $policy} { build-products $previous }
        }
    } finally {
        cd $previous
        rm --recursive --force $temp
    }
    print $"Repository: ($files | length) tracked files checked at ($tree)."
}
