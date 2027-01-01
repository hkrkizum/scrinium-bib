# Validate every manifest and local package before replacing any file.
const COMPARISONS = [docx-compare pdf-compare inference-compare]

def validate [version: string]: nothing -> nothing {

    # Product receipts allow 128 bytes. The installer stores three u16 words.
    let number = '(?:0|[1-9][0-9]*)'
    let identifier = '(?:' + $number + '|[0-9]*[A-Za-z-][0-9A-Za-z-]*)'
    let core = [$number $number $number] | str join \.
    let format = '^' + $core + '(?:-' + $identifier + '(?:\.' + $identifier + ')*)?\z'
    if $version !~ $format or ($version | str length) > 128 or (
        $version | str replace --regex '-.*$' '' | split row . | any {|word| ($word | str length) > 5 or ($word | into int) > 65535 }
    ) {
        error make --unspanned "Expected X.Y.Z or X.Y.Z-prerelease within receipt and PE limits"
    }
}

def read-file [path: path]: nothing -> string {
    if ($path | path type) != file or ($path | path expand) != ($path | path expand --no-symlink) {
        error make --unspanned $"Expected a regular file: ($path)"
    }
    try { open --raw $path } catch {|err| error make --unspanned $"Cannot read ($path): ($err.msg)" }
}

def parse-file [path: path]: string -> record {
    let raw = $in
    try {
        $raw | from toml
    } catch {|err|
        error make --unspanned $"Invalid TOML in ($path): ($err.msg)"
    }
}

def check-paths [path: path, manifest: record]: nothing -> nothing {
    let targets = $manifest.target? | default {} | values
    for table in ([$manifest] | append $targets) {
        for key in [dependencies dev-dependencies build-dependencies] {
            let specs = $table | get --optional $key | default {}
            for dep in ($specs | transpose name spec) {
                if ($dep.spec | describe) == string or 'path' not-in $dep.spec { continue }
                let dir = $path | path dirname | path join $dep.spec.path | path expand
                if ($dir | path dirname) != ('crates' | path expand) or ($dir | path join Cargo.toml | path type) != file or 'version' in $dep.spec {
                    error make --unspanned $"($path): expected an unversioned local crate for ($dep.name)"
                }
            }
        }
    }
}

# Edit only the original version field. Preserve quotes, whitespace and CRLF.
def replace-version [version: string]: string -> string {
    str replace --multiline r#'^([ \t]*version[ \t]*=[ \t]*["'])[^"']+(?=["'])'# ('${1}' + $version)
}

def mirror [path: path, version: string]: nothing -> record {
    let before = read-file $path
    let header = if $path == Cargo.toml { '[workspace.package]' } else { '[package]' }
    let parts = $before | split row $header
    if ($parts | length) != 2 { error make --unspanned $"($path): expected ($header)" }
    let after = ($parts | first) + $header + ($parts | last | replace-version $version)
    let doc = $after | parse-file $path
    let table = if $path == Cargo.toml { $doc.workspace } else { $doc }
    if $table.package.version != $version { error make --unspanned $"($path): cannot update ($header)" }
    {path: $path, before: $before, after: $after}
}

def lockfile [lock: record, versions: record]: nothing -> record {
    let path = $lock.path
    let required = $lock.required
    let before = read-file $path
    let packages = $before | parse-file $path | get package
    let locals = $packages | where source? == null
    let names = $locals | get name
    let deps = $locals | each {|p| $p.dependencies? | default [] } | flatten | where $it in $versions
    if ($names | uniq | length) != ($names | length) or ($required | append $deps | any {|name| $name not-in $names }) {
        error make --unspanned $"($path): missing or duplicate local package"
    }
    let blocks = $before | split row '[[package]]'
    if ($blocks | length) != 1 + ($packages | length) {
        error make --unspanned $"($path): ambiguous lock format"
    }
    let edited = $packages | enumerate | each {|entry|
        let p = $entry.item
        let body = $blocks | get --optional ($entry.index + 1)
        if $body == null { error make --unspanned $"($path): missing lock block for ($p.name)" }
        if 'source' in $p {
            $body
        } else {
            let version = $versions | get --optional $p.name
            if $version == null { error make --unspanned $"($path): unknown local package ($p.name)" }
            let updated = $body | replace-version $version
            if ($updated | parse-file $path | get version) != $version { error make --unspanned $"($path): cannot update ($p.name)" }
            $updated
        }
    }
    let after = $edited | prepend ($blocks | first) | str join '[[package]]'
    {path: $path, before: $before, after: $after}
}

def plan [version: string, workspace: record]: nothing -> list<any> {
    validate $version
    check-paths Cargo.toml $workspace
    let tools = $COMPARISONS | each {|name| 'crates' | path join $name }
    let known = $workspace.members | append $tools
    if ($known | uniq | length) != ($known | length) {
        error make --unspanned "Cargo.toml: repeated member or comparison in workspace"
    }
    for path in (glob crates/*/Cargo.toml) {
        if ($path | path dirname | path relative-to $env.PWD) not-in $known {
            error make --unspanned $"Unregistered package ($path)"
        }
    }
    mut versions = {}
    mut locks = []
    mut members = []
    for dir in $known {
        let path = $dir | path join Cargo.toml
        let manifest = read-file $path | parse-file $path
        let pkg = $manifest.package
        check-paths $path $manifest
        let compare = $dir in $tools
        if not $compare {
            if 'workspace' in $manifest or $pkg.version != {workspace: true} {
                error make --unspanned $"($path): expected a member inheriting version.workspace"
            }
            let lock = $dir | path join Cargo.lock
            if ($lock | path type) != null { error make --unspanned $"Unexpected member lockfile: ($lock)" }
            $members ++= [$pkg.name]
        } else {
            if 'workspace' not-in $manifest or $pkg.version != 0.0.0 {
                error make --unspanned $"($path): expected a standalone comparison at 0.0.0"
            }
            $locks ++= [
                {
                    path: ($dir | path join Cargo.lock)
                    required: [$pkg.name]
                }
            ]
        }
        $versions = $versions | insert $pkg.name (if $compare { '0.0.0' } else { $version })
    }
    let manifests = [Cargo.toml dist-workspace.toml] | each {|path| mirror $path $version }
    let versions = $versions
    # Comparisons may lock path dependencies from the product, never the reverse.
    let root = lockfile {path: Cargo.lock, required: $members} ($versions | select ...$members)
    let resolved = $locks | each {|lock| lockfile $lock $versions }
    [...$manifests $root ...$resolved] | where before != $it.after
}

def replace [path: path, text: string]: nothing -> nothing {
    let temp = ^mktemp $"--tmpdir=($path | path dirname)" | str trim
    try {
        $text | save --raw --force $temp
        chmod $"--reference=($path)" $temp
        mv --force $temp $path
    } finally {
        rm --force $temp
    }
}

# Commit a validated plan, restoring earlier writes on a failed replacement.
export def apply-updates [...changes: record]: nothing -> nothing {
    mut written = []
    let failure = try {
        for change in $changes {
            if (read-file $change.path) != $change.before {
                error make --unspanned $"($change.path) changed during the update"
            }
            replace $change.path $change.after
            $written ++= [$change]
        }
        null
    } catch {|err| $err.msg }
    if $failure != null {
        for change in $written { replace $change.path $change.before }
        error make --unspanned $failure
    }
}

def main [
    command: string # Check all local package versions or bump them together.
    version?: string # New release version for the bump command.
]: nothing -> nothing {
    let workspace = read-file Cargo.toml | parse-file Cargo.toml | get workspace
    let target = $version | default $workspace.package.version
    let changes = plan $target $workspace
    if $command == check and $version == null {
        if ($changes | is-not-empty) {
            error make --unspanned $"Expected ($target) in ($changes | get path | str join ', ')"
        }
    } else if $command == bump and $version != null {
        apply-updates ...$changes
    } else {
        error make --unspanned 'Use check or bump VERSION'
    }
    print $target
}
