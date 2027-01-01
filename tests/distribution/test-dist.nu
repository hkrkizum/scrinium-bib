use std/assert
use ../../scripts/build/build.nu [build-args metadata-args]
use ../../scripts/build/windows-imports.nu unexpected-dlls
use ../../scripts/build/linux-runtime.nu check-abi

# Exercise the real cargo-dist planner without compiling either target.
def main []: nothing -> nothing {
    # A cross-build must never compile the GUI or verification helpers for the CLI.
    let musl = "x86_64-unknown-linux-musl"
    let gnu = "x86_64-pc-windows-gnu"
    assert equal (metadata-args $musl) ['--no-deps']
    for target in [$gnu x86_64-unknown-linux-gnu] {
        assert equal (metadata-args $target --library) ['--features' scrinium-bib/library '--filter-platform' $target]
    }
    assert equal (build-args $musl reference-cli) [
        '--locked'
        '--release'
        '--target'
        $musl
        '--package'
        reference-cli
        '--bin'
        reference-cli
    ]
    assert equal (build-args $gnu scrinium-bib) [
        '--locked'
        '--release'
        '--target'
        $gnu
        '--package'
        scrinium-bib
        '--bin'
        scrinium-bib
        '--features'
        library
    ]

    # Enforce the runtime contract even on builders with all X11 libraries.
    let libc = " 0x01 (NEEDED) Shared library: [libc.so.6]"
    let core = $libc + (char nl) + " 0x01 (NEEDED) Shared library: [libxcb.so.1]"
    let jammy = " 0x01: Name: GLIBC_2.35  Flags: none  Version: 3"
    check-abi $core $jammy
    check-abi $core ($jammy | str replace "2.35" 2.2.5)
    let unsafe_xcb = try {
        check-abi $libc $jammy
        true
    } catch {
        false
    }
    if $unsafe_xcb { error make --unspanned "Missing shared libxcb" }
    for library in [
        libxcb-xkb.so.1
        libxkbcommon-x11.so.0
        libxkbcommon.so.0
        libunexpected.so
        /usr/lib/libc.so.6
    ] {
        let dynamic = $core + (char nl) + $" 0x01 \(NEEDED\) Shared library: [($library)]"
        let rejected = try {
            check-abi $dynamic $jammy
            false
        } catch {
            true
        }
        if not $rejected { error make --unspanned $"Accepted a host dependency: ($library)" }
    }
    for version in [
        "2.36"
        "2.39"
        "2.100"
        2.35.0.1
        2.x
        "3.0"
        PRIVATE
    ] {
        let newer = $jammy | str replace "2.35" $version
        let rejected = try {
            check-abi $core $newer
            false
        } catch {
            true
        }
        if not $rejected { error make --unspanned $"Accepted incompatible glibc: ($version)" }
    }
    # Only the GUI queries the Windows certificate store for HTTPS.
    let tls = [bcrypt.dll crypt32.dll ncrypt.dll secur32.dll]
    let imports = $tls | append [kernel32.dll api-ms-win-core-synch-l1-2-0.dll third-party.dll]
    if ($imports | unexpected-dlls --library) != [third-party.dll] {
        error make --unspanned "Wrong GUI certificate store DLL policy"
    }
    if ($imports | unexpected-dlls) != ($tls | append third-party.dll) {
        error make --unspanned "Unexpected CLI certificate store dependency"
    }
    let inputs = try {
        python3 -B tests/release/test_notices.py
        cargo run --quiet --locked -p scrinium-e2e --bin desktop-qa -- distribution attribution crates/reference-citation/assets
        {
            plan: (dist plan --output-format=json | from json)
            config: (open dist-workspace.toml)
        }
    } catch {|err|
        error make --unspanned $"Cannot verify notices or release plan: ($err.msg)"
    }
    let plan = $inputs.plan
    let config = $inputs.config
    if $plan.dist_version != $config.dist.cargo-dist-version or $plan.announcement_tag != $"v($config.package.version)" {
        error make --unspanned "Unexpected dist version or release tag"
    }
    for pair in [
        [file, suffix];
        [scrinium-bib-x86_64-pc-windows-gnu.zip, .exe]
        [scrinium-bib-x86_64-unknown-linux-gnu.tar.gz, ""]
    ] {
        let artifact = $plan.artifacts | get --optional $pair.file
        if $artifact == null {
            error make --unspanned $"Missing archive in release plan: ($pair.file)"
        }
        let expected = [$"scrinium-bib($pair.suffix)"]
        if ($artifact.assets.path | sort) != ($expected | sort) or $artifact.checksum != $"($pair.file).sha256" {
            error make --unspanned $"Wrong distribution contents: ($pair.file)"
        }
    }
    let wrong = with-env {GITHUB_REF_TYPE: tag GITHUB_REF_NAME: v0.0.0-invalid} {
        nu --no-config-file scripts/release/dist.nu plan | complete
    }
    if $wrong.exit_code == 0 {
        error make --unspanned "Mismatched release tag accepted"
    }
    nu --no-config-file scripts/release/dist.nu plan
}
