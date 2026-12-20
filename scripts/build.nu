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

def check-windows [binary: path, --library, --dll]: nothing -> nothing {

    # Keep the import list explicit so a new redistributable cannot slip into a release.
    let system = [
        advapi32.dll
        bcryptprimitives.dll
        combase.dll
        comctl32.dll
        d2d1.dll
        d3d11.dll
        dcomp.dll
        dwmapi.dll
        dwrite.dll
        dxgi.dll
        gdi32.dll
        gdiplus.dll
        icuuc.dll
        imm32.dll
        kernel32.dll
        ktmw32.dll
        msvcrt.dll
        ntdll.dll
        ole32.dll
        oleaut32.dll
        propsys.dll
        rpcrt4.dll
        shell32.dll
        uiautomationcore.dll
        user32.dll
        userenv.dll
        winmm.dll
        ws2_32.dll
    ]
    let headers = x86_64-w64-mingw32-objdump -p $binary | collect
    let subsystem = if $library { "Windows GUI" } else { "Windows CUI" }
    if not $dll and ($headers | lines | where $it starts-with Subsystem | str join) !~ $subsystem {
        error make --unspanned $"Expected ($subsystem) subsystem: ($binary)"
    }
    let imports = $headers
    | parse --regex 'DLL Name: (?P<dll>\S+)'
    | get dll
    | str lowercase
    | uniq
    if ($imports | is-empty) {
        error make --unspanned $"No DLL imports found in ($binary)"
    }
    let unknown = $imports | where $it not-in $system and $it !~ '^api-ms-win-.*\.dll$'
    if ($unknown | is-not-empty) {
        error make --unspanned $"Unexpected Windows DLLs: ($unknown | str join ', ')"
    }
    print $"Windows DLLs: ($imports | str join ', ')"
}

def main [
    platform: string # Target operating system (linux or windows).
    --library # Build the desktop app instead of the CLI.
]: nothing -> nothing {
    let target = match $platform {
        linux if $library => "x86_64-unknown-linux-gnu"
        linux => "x86_64-unknown-linux-musl"
        windows => "x86_64-pc-windows-gnu"
        _ => { error make --unspanned "Expected linux or windows" }
    }
    if $env.SCRINIUM_PROFILE? != cross {
        let flags = if $library { ["--library"] } else { [] }
        exec ./scripts/dev.nu cross -c nu --no-config-file scripts/build.nu $platform ...$flags
    }

    let manifest = if $library {
        ["--manifest-path" tools/gpui-probe/Cargo.toml "--features" library]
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
    cargo build --locked --release --target $target ...$manifest ...$scope
    let output = $metadata.target_directory | path join $target release
    $env.LC_ALL = "C"
    if $library {
        nu --no-config-file scripts/pdfium.nu $platform $output
    }
    if $platform == windows {
        check-windows ($output | path join $"($name).exe") --library=$library
        if $library {
            # Runtime binding keeps the renderer out of the EXE import table.
            check-windows ($output | path join pdfium pdfium.dll) --dll
        }
    } else {
        check-linux ($output | path join $name) --static=(not $library)
    }
}
