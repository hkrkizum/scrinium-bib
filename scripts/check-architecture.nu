# Keep the default shell lightweight, including when creating a PR from a worktree.
def main []: nothing -> nothing {
    if $env.SCRINIUM_PROFILE? != desktop {
        exec ./scripts/dev.nu desktop -c nu --no-config-file scripts/check-architecture.nu
    }

    try {
        cargo nextest run --locked --manifest-path crates/scrinium-bib/Cargo.toml --no-default-features --lib --test architecture
        python3 -B tests/architecture.py bylaw
        cargo bylaw check --config bylaw.toml
        cargo bylaw check --config bylaw-runtime.toml
        cargo bylaw check --config bylaw-desktop.toml
    } catch {|err|
        error make --unspanned $"Architecture check failed: ($err.msg)"
    }
}
