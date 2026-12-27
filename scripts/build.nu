use windows-imports.nu unexpected-dlls

# Match the entry points and shader profiles used by gpui_renderer_d3d11's build.rs.
def compile-shaders [metadata: record]: nothing -> string {
    let renderer = $metadata.packages | where name == gpui_renderer_d3d11 | first
    let source = $renderer.manifest_path | path dirname | path join src shaders.hlsl
    let output = $metadata.target_directory | path join gpui-shaders
    let modules = [
        quad
        opaque_quad
        shadow
        path_tile
        underline
        monochrome_sprite
        subpixel_sprite
        polychrome_sprite
    ]
    try {
        mkdir $output
        for module in $modules {
            for stage in [[entry, suffix]; [vertex, vs] [fragment, ps]] {
                let file = $output | path join $"($module)_($stage.suffix).cso"
                let entry = $"($module)_($stage.entry)"
                let profile = $"($stage.suffix)_4_1"
                let code = vkd3d-compiler -x hlsl -b dxbc-tpf -p $profile -e $entry -o - $source | collect
                if not ($code | bytes starts-with ("DXBC" | into binary)) {
                    error make --unspanned $"Missing DXBC shader for ($entry)"
                }
                if not ($file | path exists) or (open --raw $file) != $code {
                    $code | save --force $file
                }
            }
        }
    } catch {|err|
        error make --unspanned $"Cannot compile GPUI shaders: ($err.msg)"
    }
    $output
}

def check-linux [binary: path, --static]: nothing -> nothing {
    if (readelf -p .comment $binary) !~ 'mold ' {
        error make --unspanned $"Expected a mold-linked executable: ($binary)"
    }
    if $static and ((readelf -lW $binary) =~ INTERP or (readelf -dW $binary) =~ NEEDED) {
        error make --unspanned $"Expected a fully static executable: ($binary)"
    }
}

def check-system-linux [binary: path]: nothing -> nothing {
    let headers = readelf -lW $binary | collect
    let loader = 'Requesting program interpreter: /lib64/ld-linux-x86-64\.so\.2\]'
    if $headers !~ $loader {
        error make --unspanned $"Unexpected Linux interpreter: ($binary)"
    }

    # Reject embedded search paths and direct paths in DT_NEEDED, even if
    # they happen to exist on this builder.
    let dynamic = readelf -dW $binary | collect
    if $dynamic !~ '\(NEEDED\)' or $dynamic =~ '\((RPATH|RUNPATH)\)|\(NEEDED\).*/' {
        error make --unspanned $"Expected shared libraries by name without a runtime search path: ($binary)"
    }
    let deps = /usr/bin/env -i LC_ALL=C PATH=/usr/bin:/bin /usr/bin/ldd $binary | complete
    let invalid = $deps.stdout | lines | where $it =~ '=> ' and $it !~ '=> /(usr/)?lib(64)?/'
    if $deps.exit_code != 0 or $deps.stderr =~ 'not found' or ($invalid | is-not-empty) {
        error make --unspanned $"Missing or non-system Linux dependencies: ($binary)\n($deps.stdout)($deps.stderr)"
    }
}

def system-link-args []: nothing -> list<string> {

    # Only change the final link. Keep the pinned Rust toolchain and build
    # scripts, but bypass the Nix compiler and mold wrappers that inject RPATH.
    let mold = $env.CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER
    [
        "-C" linker=/usr/bin/gcc
        "-C" linker-features=-lld
        "-C" $"link-arg=-B($mold | path dirname)"
        "-C" link-arg=-fuse-ld=mold
        "-L" native=/usr/lib/x86_64-linux-gnu
    ]
}

# Match top-level resource types and the first numeric ID in each name table
# from the pinned MinGW objdump. GPUI loads RT_GROUP_ICON 1 and supplies its
# own RT_MANIFEST 1. The RT_ICON count must match the ICO directory.
def check-window-icon [headers: string]: nothing -> nothing {
    let images = try {
        open --raw assets/scrinium-bib.ico | bytes at 4..5 | into int --endian little
    } catch {|err|
        error make --unspanned $"Cannot read the Windows icon directory: ($err.msg)"
    }
    let entries = $headers
    | parse --regex '(?m)^\w+ +Entry: ID: 0x0*(?<kind>\w+),.*\n.*Name Table:.*Num Names: 0, IDs: (?<count>\d+)\n.*Entry: ID: 0x0*(?<first>\w+),'
    for entry in [[kind, count]; ["3", $images] [e, 1] ["18", 1]] {
        let types = $entries | where kind == $entry.kind and first == "1"
        if ($types | length) != 1 or ($types.0.count | into int) != $entry.count {
            error make --unspanned $"Invalid Windows resource type 0x($entry.kind) for scrinium-bib"
        }
    }
}

def check-windows [binary: path, --library]: nothing -> nothing {
    let headers = x86_64-w64-mingw32-objdump -p $binary | collect
    let subsystem = if $library { "Windows GUI" } else { "Windows CUI" }
    if ($headers | lines | where $it starts-with Subsystem | str join) !~ $subsystem {
        error make --unspanned $"Expected ($subsystem) subsystem: ($binary)"
    }
    if $library {
        check-window-icon $headers
    }
    let imports = $headers
    | parse --regex 'DLL Name: (?P<dll>\S+)'
    | get dll
    | str lowercase
    | uniq
    if ($imports | is-empty) {
        error make --unspanned $"No DLL imports found in ($binary)"
    }
    let unknown = $imports | unexpected-dlls --library=$library
    if ($unknown | is-not-empty) {
        error make --unspanned $"Unexpected Windows DLLs: ($unknown | str join ', ')"
    }
    print $"Windows DLLs: ($imports | str join ', ')"
}

def main [
    platform: string # Target operating system (linux or windows).
    --word # Embed the experimental x64 add-in in a separate preview build.
    --library # Build the desktop app instead of the CLI.
    --system-linux # Link the Linux desktop app against the host distribution.
]: nothing -> nothing {
    if $word and (not $library or $platform != windows) {
        error make --unspanned "--word requires windows --library"
    }
    if $system_linux and (not $library or $platform != linux) {
        error make --unspanned "--system-linux requires linux --library"
    }
    let target = match $platform {
        linux if $library => "x86_64-unknown-linux-gnu"
        linux => "x86_64-unknown-linux-musl"
        windows => "x86_64-pc-windows-gnu"
        _ => { error make --unspanned "Expected linux or windows" }
    }
    if $env.SCRINIUM_PROFILE? != cross {
        let flags = if $word { ["--library" "--word"] } else if $system_linux { ["--library" "--system-linux"] } else if $library { ["--library"] } else { [] }
        exec ./scripts/dev.nu cross -c nu --no-config-file scripts/build.nu $platform ...$flags
    }

    let profile = if $word { "word-preview" } else { "release" }
    let feature = if $word { "word" } else { "library" }
    if $word {
        let ffi = [--manifest-path crates/reference-word-ffi/Cargo.toml --locked]
        let dir = try {
            cargo build ...$ffi --lib --release --target $target
            cargo metadata ...$ffi --format-version 1 --no-deps | from json | get target_directory
        } catch {|err|
            error make --unspanned $"Cannot build Word add-in: ($err.msg)"
        }
        $env.SCRINIUM_WORD_DLL = $dir | path join $target release scrinium_word.dll
    }
    let manifest = if $library {
        ["--manifest-path" tools/gpui-probe/Cargo.toml "--features" $feature]
    } else {
        []
    }
    let shaders = $library and $platform == windows
    let filter = if $shaders { ["--filter-platform" $target] } else { ["--no-deps"] }
    let metadata = try {
        cargo metadata --locked --format-version 1 ...$manifest ...$filter | from json
    } catch {|err|
        error make --unspanned $"Cannot read Cargo metadata: ($err.msg)"
    }
    if $shaders {
        $env.GPUI_SHADERS_DIR = compile-shaders $metadata
    }

    let name = if $library { "scrinium-bib" } else { "reference-cli" }
    let scope = if $library { ["--bin" $name] } else { ["--workspace"] }
    let args = [
        "--locked"
        "--profile" $profile
        "--target" $target
        ...$manifest
        ...$scope
    ]
    try {
        if $system_linux {
            cargo rustc ...$args -- ...(system-link-args)
        } else {
            cargo build ...$args
        }
    } catch {|err|
        error make --unspanned $"Cannot build ($name) for ($target): ($err.msg)"
    }
    let output = $metadata.target_directory | path join $target $profile
    $env.LC_ALL = "C"
    if $platform == windows {
        check-windows ($output | path join $"($name).exe") --library=$library
    } else {
        check-linux ($output | path join $name) --static=(not $library)
        if $system_linux {
            check-system-linux ($output | path join $name)
        }
    }
}
