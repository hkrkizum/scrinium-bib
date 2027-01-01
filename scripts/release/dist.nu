def release-tag []: nothing -> string {
    let result = nu --no-config-file scripts/release/release_version.nu check | complete
    if $result.exit_code != 0 {
        error make --unspanned ($result.stderr | str trim)
    }
    let version = $result.stdout | str trim
    let tag = $"v($version)"
    if $env.GITHUB_REF_TYPE? == tag and $env.GITHUB_REF_NAME? != $tag {
        error make --unspanned $"Release tag must match the workspace version: ($tag)"
    }
    $tag
}

def "main plan" []: nothing -> nothing {
    dist plan --tag (release-tag)
}

# cargo-dist runs this command once per target. Only expose the executable
# after the build and all dependency checks have succeeded.
def "main stage" []: nothing -> nothing {
    let target = $env.CARGO_DIST_TARGET
    if $target != $env.SCRINIUM_DIST_TARGET? {
        error make --unspanned "Use mise run dist:windows or dist:linux for isolated staging"
    }
    let linux = $target == x86_64-unknown-linux-gnu
    let platform = if $linux { "linux" } else { "windows" }
    let ext = if $linux { "" } else { ".exe" }
    let flags = if $linux { ["--system-linux"] } else { [] }
    nu --no-config-file scripts/build/build.nu $platform --library ...$flags

    try {
        let gui_dir = cargo metadata --locked --no-deps --format-version 1 --manifest-path crates/scrinium-bib/Cargo.toml | from json | get target_directory
        let output = $gui_dir | path join $target release
        mkdir target/dist-stage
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
    let temp = mktemp --directory | str trim
    try {
        let smoke = cargo metadata --format-version 1 --locked --no-deps | from json | get target_directory | path join debug desktop-qa
        if $linux { cargo build --locked -p scrinium-e2e --bin desktop-qa }
        cd target/distrib
        sha256sum --check $"($file).sha256"
        if $linux {
            tar -xzf $file -C $temp
        } else {
            unzip -q $file -d $temp
        }
        let root = if $linux {
            $temp | path join $stem
        } else {
            $temp
        }
        let ext = if $linux { "" } else { ".exe" }
        let expected = [$"scrinium-bib($ext)"]
        if (ls --all $root | get name | path basename | sort) != $expected {
            error make --unspanned $"Unexpected contents in ($file)"
        }
        for name in $expected {
            diff -qr ($stage | path join $name) ($root | path join $name)
        }
        if $linux {
            ^$smoke distribution bundle $root
        }
    } finally {
        rm --recursive $temp
    }
}

# Build only from the staged executable compared byte-for-byte with the ZIP.
def windows-installer [tag: string]: nothing -> nothing {
    let version = $tag | str substring 1..
    # The PE version resource accepts four numbers, even for prereleases.
    let numeric = $version | str replace --regex '-.*$' ''
    try {
        makensis -V2 -WX -NOCD $"-DVERSION=($version)" $"-DPRODUCT_VERSION=($numeric).0" scripts/release/windows-installer.nsi
        cd target/distrib
        let setup = "scrinium-bib-x86_64-pc-windows-gnu-setup.exe"
        sha256sum $setup | save --raw --force $"($setup).sha256"
        sha256sum --check $"($setup).sha256"
    } catch {|err|
        error make --unspanned $"Failed to build or verify the Windows installer: ($err.msg)"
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
        exec ./scripts/dev.nu cross -c nu --no-config-file scripts/release/dist.nu $platform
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
        if $platform == windows { windows-installer $tag }
    } finally {
        if ("target/dist-stage" | path exists) {
            rm --recursive target/dist-stage
        }
    }
}
