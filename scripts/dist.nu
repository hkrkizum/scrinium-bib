def release-tag []: nothing -> string {
    let version = try {
        open dist-workspace.toml | get package.version
    } catch {|err|
        error make --unspanned $"Cannot read release version: ($err.msg)"
    }
    if $version !~ '^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$' {
        error make --unspanned "Expected a release or pre-release version"
    }
    let tag = $"v($version)"
    if $env.GITHUB_REF_TYPE? == tag and $env.GITHUB_REF_NAME? != $tag {
        error make --unspanned $"Release tag must match dist-workspace.toml: ($tag)"
    }
    $tag
}

def "main plan" []: nothing -> nothing {
    dist plan --tag (release-tag)
}

# cargo-dist runs this command once per target. Only expose the executables
# after both builds and all dependency checks have succeeded.
def "main stage" []: nothing -> nothing {
    let target = $env.CARGO_DIST_TARGET
    if $target != $env.SCRINIUM_DIST_TARGET? {
        error make --unspanned "Use mise run dist:windows or dist:linux for isolated PDFium staging"
    }
    let linux = $target == x86_64-unknown-linux-gnu
    let platform = if $linux { "linux" } else { "windows" }
    let cli = if $linux { "x86_64-unknown-linux-musl" } else { $target }
    let ext = if $linux { "" } else { ".exe" }
    let flags = if $linux { ["--system-linux"] } else { [] }
    nu --no-config-file scripts/build.nu $platform
    nu --no-config-file scripts/build.nu $platform --library ...$flags

    try {
        let gui_dir = cargo metadata --locked --no-deps --format-version 1 --manifest-path tools/gpui-probe/Cargo.toml | from json | get target_directory
        let cli_dir = cargo metadata --locked --no-deps --format-version 1 | from json | get target_directory
        let output = $gui_dir | path join $target release
        mkdir target/dist-stage
        cp --recursive ($output | path join pdfium) target/dist-stage
        cp ($cli_dir | path join $cli release $"reference-cli($ext)") target/dist-stage
        cp ($output | path join $"scrinium-bib($ext)") target/dist-stage
    } catch {|err|
        error make --unspanned $"Failed to stage distribution: ($err.msg)"
    }
}

def verify [platform: string]: nothing -> nothing {
    let linux = $platform == linux
    let stem = if $linux { "scrinium-bib-x86_64-unknown-linux-gnu" } else { "scrinium-bib-x86_64-pc-windows-gnu" }
    let file = if $linux { $"($stem).tar.gz" } else { $"($stem).zip" }
    let stage = "target/dist-stage" | path expand
    let checker = "scripts/pdfium.nu" | path expand
    let smoke = "tests/test_distribution.py" | path expand
    let notice = "crates/reference-citation/assets/NOTICE.txt" | path expand
    let icon = "assets/scrinium-bib.svg" | path expand
    let temp = mktemp --directory | str trim
    try {
        cd target/distrib
        sha256sum --check $"($file).sha256"
        if $linux {
            tar -xzf $file -C $temp
        } else {
            python3 -m zipfile -e $file $temp
        }
        let root = if $linux {
            $temp | path join $stem
        } else {
            $temp
        }
        let ext = if $linux { "" } else { ".exe" }
        let files = [$"scrinium-bib($ext)" $"reference-cli($ext)" pdfium]
        let expected = [...$files LICENSE NOTICE.txt README.md scrinium-bib.svg] | sort
        if (ls --all $root | get name | path basename | sort) != $expected {
            error make --unspanned $"Unexpected contents in ($file)"
        }
        for name in $files {
            diff -qr ($stage | path join $name) ($root | path join $name)
        }
        diff -q $notice ($root | path join NOTICE.txt)
        diff -q $icon ($root | path join scrinium-bib.svg)
        nu --no-config-file $checker $platform $root --archive /dev/null
        if $linux {
            python3 $smoke $root
        }
    } finally {
        rm --recursive $temp
    }
}

def main [
    platform: string # Target operating system (linux or windows).
]: nothing -> nothing {
    let target = match $platform {
        linux => "x86_64-unknown-linux-gnu"
        windows => "x86_64-pc-windows-gnu"
        _ => { error make --unspanned "Expected linux or windows" }
    }
    if $env.SCRINIUM_PROFILE? != cross {
        exec ./scripts/dev.nu cross -c nu --no-config-file scripts/dist.nu $platform
    }
    let tag = release-tag
    $env.SCRINIUM_DIST_TARGET = $target
    # A failed generic build must not fall back to binaries from a prior run.
    try {
        if ("target/dist-stage" | path exists) {
            rm --recursive target/dist-stage
        }
        if $platform == linux {
            # cargo-dist calls ldd by name. Inspect the same host libraries
            # as the system linker, independent of the Nix loader's search path.
            mkdir target/dist-stage/tools
            ln -s /usr/bin/ldd target/dist-stage/tools/ldd
            $env.PATH = $env.PATH | prepend ("target/dist-stage/tools" | path expand)
        }
        dist build --artifacts=local --target $target --tag $tag
        verify $platform
    } finally {
        if ("target/dist-stage" | path exists) {
            rm --recursive target/dist-stage
        }
    }
}
