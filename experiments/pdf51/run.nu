const TEMPLATE = path self probe.rs.in
const ROOT = path self ../..

# Inject the measurement only into a temporary copy of the locked PDF crate.
export def prepare-pdf [work: path]: nothing -> nothing {
    try {
        mkdir $work
        let manifest = $ROOT | path join Cargo.toml
        cp $manifest ($ROOT | path join Cargo.lock) $work
        for member in (open $manifest | get workspace.members) {
            let destination = $work | path join $member
            mkdir $destination
            for input in [Cargo.toml src tests examples build.rs] {
                let source = $ROOT | path join $member $input
                if ($source | path exists) { cp --recursive $source $destination }
            }
        }
        let src = $work | path join crates/reference-pdf/src
        cp $TEMPLATE ($src | path join probe.rs)
        "\ninclude!(\"probe.rs\");\n" | save --append ($src | path join tests.rs)
    } catch {|err|
        error make --unspanned $"Cannot prepare the PDF experiment in ($work): ($err.msg)"
    }
}

def main []: nothing -> nothing {
    let work = mktemp --directory
    let run = try {
        prepare-pdf $work
        let manifest = $work | path join crates/reference-pdf/Cargo.toml
        cargo test --locked --lib --manifest-path $manifest -- --exact tests::measure_page_text --nocapture | complete
    } finally {
        rm --recursive --force $work
    }
    print --stderr $run.stderr
    print $run.stdout
    if $run.exit_code != 0 or $run.stdout !~ 'test result: ok\. 1 passed' {
        error make --unspanned "PDF measurement did not pass"
    }
}
