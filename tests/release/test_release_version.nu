use std/assert
use ../../scripts/release/release_version.nu apply-updates

const OLD = '0.11.3'
const NEXT = '0.11.4-rc.1'
const APPS = [scrinium-bib reference-pdf reference-runtime reference-inference]

def snapshot []: nothing -> list<any> {
    try {
        glob **/* --no-dir | sort | each {|path| [$path (open --raw $path | hash sha256)] }
    } catch {|err| error make --unspanned $"Version fixture snapshot failed: ($err.rendered)" }
}

def task [--fails, ...args: string]: nothing -> string {
    let before = snapshot
    let result = nu --no-config-file $env.VERSION_SCRIPT ...$args | complete
    assert equal ($result.exit_code != 0) $fails $"Unexpected result for ($args): ($result.stderr)"
    if $fails or $args == [check] { assert equal (snapshot) $before }
    if $fails {
        $result.stderr
    } else {
        $result.stdout | str trim
    }
}

def fixture []: nothing -> nothing {
    let core_dir = 'crates/core'
    try {
        mkdir $core_dir
        let members = $APPS | each {|name| $"crates/($name)" } | prepend $core_dir | to json --raw
        $'[workspace]
members = ($members)
[workspace.package]
version = "($OLD)"
[workspace.dependencies.other]
version = "($OLD)"
' | save Cargo.toml
        '[package]
name = "core"
version.workspace = true
' | save ($core_dir | path join Cargo.toml)
        $"[package]\r\nversion    = '($OLD)'  # release\r\n" | save dist-workspace.toml
        let external = $'[[package]]
name = "other"
version = "($OLD)"
source = "registry+https://example.invalid"
'
        let core = $'[[package]]
name = "core"
version = "($OLD)"
'
        let apps = $APPS | each {|name|
            let dir = 'crates' | path join $name
            mkdir $dir
            $'[package]
name = "($name)"
version.workspace = true
[dependencies]
core = { path = "../core" }
' | save ($dir | path join Cargo.toml)
            $'[[package]]
name = "($name)"
version = "($OLD)"
dependencies = ["core"]
'
        } | str join
        $"version = 4\n($core)($apps)($external)" | save Cargo.lock
        for name in [docx-compare pdf-compare inference-compare] {
            let dir = 'crates' | path join $name
            mkdir $dir
            let deps = if $name == docx-compare {
                '[dependencies]
core = { path = "../core" }
'
            } else { '' }
            let locked = if $name == docx-compare {
                $'dependencies = ["core"]
($core)'
            } else { '' }
            $'[workspace]
[package]
name = "($name)"
version = "0.0.0"
($deps)' | save ($dir | path join Cargo.toml)
            $'version = 4
[[package]]
name = "($name)"
version = "0.0.0"
($locked)($external)' | save ($dir | path join Cargo.lock)
        }
    } catch {|err| error make --unspanned $"Version fixture creation failed: ($err.rendered)" }
}

def reject-edit [path: path, before: string, --to: string = '']: nothing -> nothing {
    try {
        let initial = open --raw $path
        let changed = $initial | str replace $before $to
        assert not equal $initial $changed
        $changed | save --force $path
        assert ($path in (task --fails check))
        $initial | save --force $path
    } catch {|err| error make --unspanned $"Invalid version test failed: ($err.rendered)" }
}

def exercise []: nothing -> nothing {
    fixture
    try {
        let before = snapshot
        assert equal (task check) $OLD
        assert equal (task bump $NEXT) $NEXT
        assert equal (task check) $NEXT
        assert equal (open --raw dist-workspace.toml) $"[package]\r\nversion    = '($NEXT)'  # release\r\n"
        assert equal (open Cargo.toml).workspace.dependencies.other.version $OLD
        for lock in (glob **/Cargo.lock) {
            let packages = open --raw $lock | from toml | get package
            for p in $packages {
                let expected = if $p.name == other { $OLD } else if ($p.name | str ends-with '-compare') { '0.0.0' } else { $NEXT }
                assert equal $p.version $expected
            }
        }
        assert equal (task bump $OLD) $OLD
        assert equal (snapshot) $before

        for path in [dist-workspace.toml Cargo.lock crates/docx-compare/Cargo.lock] {
            reject-edit $path $OLD --to $NEXT
        }
        for name in $APPS {
            let dir = 'crates' | path join $name
            let manifest = $dir | path join Cargo.toml
            let lock = $dir | path join Cargo.lock
            reject-edit $manifest 'version.workspace = true' --to $'version = "($OLD)"'
            reject-edit $manifest '[package]' --to "[workspace]\n[package]"
            reject-edit Cargo.lock $'name = "($name)"' --to 'name = "gone"'
            touch $lock
            assert ($lock in (task --fails check))
            rm $lock
        }
        reject-edit Cargo.toml 'members = [' --to 'members = ["crates/docx-compare",'
        reject-edit Cargo.lock 'version = 4' --to 'version = 4
[[package]]
name = "docx-compare"
version = "0.0.0"
'
        reject-edit crates/docx-compare/Cargo.toml '[workspace]'
        reject-edit crates/pdf-compare/Cargo.toml 0.0.0 --to $OLD
        for bad in [
            v1.2.3
            1x2x3
            1.2x3
            '1.2'
            1.2.03
            1.2.3-x..1
            1.2.3-01
            1.2.3+meta
            "1.2.3\n"
            1.2.3-
            65536.0.0
            1.65536.0
            1.2.65536
            ('1.2.3-' + ('' | fill --character a --width 123))
        ] {
            assert ('Expected X.Y.Z' in (task --fails bump $bad))
        }
        for good in [
            65535.65535.65535
            1.2.3-alpha-2.0
            ('1.2.3-' + ('' | fill --character a --width 122))
            $OLD
        ] {
            assert equal (task bump $good) $good
            assert equal (task check) $good
        }
        reject-edit crates/docx-compare/Cargo.lock $'[[package]]
name = "core"
version = "($OLD)"
'
        reject-edit Cargo.lock 'source = ' --to 'description = '
        (reject-edit
            crates/core/Cargo.toml
            'version.workspace = true'
            --to $'version = "($OLD)"'
        )
        reject-edit crates/scrinium-bib/Cargo.toml ../core --to ../../vendor/core
        (reject-edit
            crates/scrinium-bib/Cargo.toml
            '"../core"'
            --to '"../core", version = "1.2.3"'
        )
        mkdir crates/future
        touch crates/future/Cargo.toml
        assert ('future' in (task --fails check))
        rm --recursive crates/future

        # The second file changes after planning. The first write must roll back.
        let changes = [
            {
                path: Cargo.toml
                before: (open --raw Cargo.toml)
                after: new
            }
            {path: Cargo.lock, before: stale, after: new}
        ]
        assert error { apply-updates ...$changes }
        assert equal (snapshot) $before
        mv crates/pdf-compare/Cargo.lock other.lock
        assert ('crates/pdf-compare/Cargo.lock' in (task --fails bump $NEXT))
        ln -s ../../other.lock crates/pdf-compare/Cargo.lock
        assert ('crates/pdf-compare/Cargo.lock' in (task --fails bump $NEXT))
    } catch {|err| error make --unspanned $"Version exercise failed: ($err.rendered)" }
}

def main []: nothing -> nothing {
    $env.VERSION_SCRIPT = ('scripts/release/release_version.nu' | path expand)
    let original = $env.PWD
    let tmp = mktemp --directory | str trim
    try {
        cd $tmp
        exercise
    } finally {
        cd $original
        rm --recursive $tmp
    }
    print "Release version checks passed"
}
