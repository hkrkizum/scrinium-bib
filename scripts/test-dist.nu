use windows-imports.nu unexpected-dlls

# Exercise the real cargo-dist planner without compiling either target.
def main []: nothing -> nothing {
    # Only the GUI queries the Windows certificate store for HTTPS.
    let tls = [bcrypt.dll crypt32.dll ncrypt.dll secur32.dll]
    let imports = $tls | append [kernel32.dll api-ms-win-core-synch-l1-2-0.dll third-party.dll]
    if ($imports | unexpected-dlls --library) != [third-party.dll] {
        error make --unspanned "Wrong GUI certificate store DLL policy"
    }
    if ($imports | unexpected-dlls) != ($tls | append third-party.dll) {
        error make --unspanned "Unexpected CLI or PDFium certificate store dependency"
    }
    let inputs = try {
        python3 -B tests/test_notices.py
        python3 tests/test_distribution.py --attribution-only crates/reference-citation/assets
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
        let expected = [
            LICENSE
            NOTICE.txt
            README.md
            pdfium
            scrinium-bib.svg
            $"reference-cli($pair.suffix)"
            $"scrinium-bib($pair.suffix)"
        ]
        if ($artifact.assets.path | sort) != ($expected | sort) or $artifact.checksum != $"($pair.file).sha256" {
            error make --unspanned $"Wrong distribution contents: ($pair.file)"
        }
    }
    let wrong = with-env {GITHUB_REF_TYPE: tag GITHUB_REF_NAME: v0.0.0-invalid} {
        nu --no-config-file scripts/dist.nu plan | complete
    }
    if $wrong.exit_code == 0 {
        error make --unspanned "Mismatched release tag accepted"
    }
    nu --no-config-file scripts/dist.nu plan
}
