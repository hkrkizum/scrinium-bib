use ../build/desktop.nu prepare-desktop

# Locate workspace binaries, including any explicit target directories.
def main [
    action: string # Build or run the selected desktop or manuscript checks
]: nothing -> nothing {
    try {
        if $action in [build manuscripts] and $env.SCRINIUM_QA_BUILT? != '1' {
            prepare-desktop
        }
        let root = cargo metadata --locked --no-deps --format-version 1 | from json | get target_directory
        let app = $root | path join debug scrinium-bib
        let driver = $root | path join debug desktop-qa
        let fixture = $root | path join debug examples quarto_fixture
        match $action {
            build => {
                cargo build --locked --manifest-path crates/scrinium-bib/Cargo.toml --features library --bin scrinium-bib
                cargo build --locked -p scrinium-e2e --bin desktop-qa
                cargo build --locked -p reference-citation --example quarto_fixture
            }
            desktop => { ^$driver run $app target/e2e }
            pandoc => { ^$driver quarto $fixture --pandoc }
            quarto => {
                cargo build --locked -p scrinium-e2e --bin desktop-qa
                cargo build --locked -p reference-citation --example quarto_fixture
                ^$driver quarto $fixture
            }
            manuscripts => {
                if $env.SCRINIUM_QA_BUILT? != '1' {
                    cargo build --locked -p scrinium-e2e --bin desktop-qa
                    cargo build --locked --manifest-path crates/scrinium-bib/Cargo.toml --features library --bin scrinium-bib
                }
                ^$driver perf word-many $app
            }
            _ => { error make --unspanned "Unknown E2E action" }
        }
    } catch {|err| error make --unspanned $"E2E ($action) failed: ($err.msg)" }
}
