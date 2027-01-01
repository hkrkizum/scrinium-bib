use ../read.nu [read-text read-config]
use std/assert
use ../../experiments/db51/run.nu prepare-db
use ../../experiments/pdf51/run.nu prepare-pdf

def verify [work: path, root: path]: nothing -> nothing {
    try { cd $work } catch {|err| error make $err.raw }
    let db = $work | path join db
    let pdf = $work | path join pdf
    prepare-db $db
    prepare-pdf $pdf
    assert equal (read-config db/Cargo.toml).package.name research-db
    assert equal (read-text db/src/main.rs) (read-text ($root | path join experiments/db51/probe.rs.in))
    assert equal (read-text pdf/crates/reference-pdf/src/probe.rs) (read-text ($root | path join experiments/pdf51/probe.rs.in))
    assert equal (read-text pdf/Cargo.lock) (read-text ($root | path join Cargo.lock))
    assert ('include!("probe.rs");' in (read-text pdf/crates/reference-pdf/src/tests.rs))
    let metadata = try {
        cargo metadata --manifest-path pdf/crates/reference-pdf/Cargo.toml --locked --no-deps --format-version 1 | from json
    } catch {|err| error make $err.raw }
    assert equal $metadata.workspace_root $pdf
    check-templates $root
    compile-atlas $root
}

def check-templates [root: path]: nothing -> nothing {
    let templates = glob ($root | path join 'experiments/*/probe.rs.in')
    assert ($templates | is-not-empty) "No Rust templates found"
    for template in $templates {
        let result = rustfmt --edition 2024 --emit stdout $template | complete
        assert equal $result.exit_code 0 $"Cannot parse ($template): ($result.stderr)"
    }
}

def compile-atlas [root: path]: nothing -> nothing {
    let domain = $root | path join crates/reference-domain/src/lib.rs
    let atlas = $root | path join experiments/atlas57/probe.rs.in
    rustc --edition=2024 --crate-name reference_domain --crate-type rlib -Funsafe_code $domain
    rustc --edition=2024 --crate-name atlas -Funsafe_code $atlas --extern reference_domain=libreference_domain.rlib -o atlas
    let empty = "" | ./atlas | complete
    assert ($empty.exit_code != 0) "Atlas should reject an incomplete sample"
}

def main []: nothing -> nothing {
    let work = mktemp --directory
    try {
        verify $work ($env.FILE_PWD | path dirname --num-levels 2)
    } finally {
        rm --recursive --force $work
    }
    print "Experiment templates: generated DB and PDF inputs, parsed Rust sources and checked Atlas rejection."
}
