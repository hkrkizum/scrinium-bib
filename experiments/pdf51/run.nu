const TEMPLATE = path self probe.rs.in
const SOURCE = path self ../../crates/reference-pdf

# Inject the measurement only into a temporary copy of the locked PDF crate.
export def prepare-pdf [work: path]: nothing -> nothing {
    try {
        mkdir $work
        for file in [Cargo.toml Cargo.lock src] {
            cp --recursive ($SOURCE | path join $file) $work
        }
        cp $TEMPLATE ($work | path join src/probe.rs)
        "\ninclude!(\"probe.rs\");\n" | save --append ($work | path join src/tests.rs)
    } catch {|err|
        error make --unspanned $"Cannot prepare the PDF experiment in ($work): ($err.msg)"
    }
}

def main []: nothing -> nothing {
    let work = mktemp --directory
    try {
        prepare-pdf $work
        let manifest = $work | path join Cargo.toml
        let run = cargo test --locked --lib --manifest-path $manifest -- --exact tests::measure_page_text --nocapture | complete
        print --stderr $run.stderr
        print $run.stdout
        if $run.exit_code != 0 or $run.stdout !~ 'test result: ok\. 1 passed' {
            error make --unspanned "PDF measurement did not pass"
        }
    } finally {
        rm --recursive --force $work
    }
}
