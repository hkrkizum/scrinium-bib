# Exercise the real cargo-dist planner without compiling either target.
def main []: nothing -> nothing {
    let inputs = try {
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
