const TEMPLATE = path self probe.rs.in

# Generate a stand-alone experiment with pinned direct dependencies.
export def prepare-db [work: path]: nothing -> nothing {
    try {
        mkdir ($work | path join src)
        cp $TEMPLATE ($work | path join src/main.rs)
        '[workspace]
[package]
name = "research-db"
version = "0.0.0"
edition = "2024"
publish = false
[dependencies]
duckdb = { default-features = false, version = "=1.20001.0" }
rusqlite = { version = "=0.44.0", features = ["functions", "bundled"] }
[dev-dependencies]
tempfile = { version = "=3.27.0", default-features = false }
[profile.release]
opt-level = 2
strip = true
' | save ($work | path join Cargo.toml)
    } catch {|err|
        error make --unspanned $"Cannot prepare the database experiment in ($work): ($err.msg)"
    }
}

def write-rows [pass: int]: string -> nothing {
    let rows = $in | lines
    for row in $rows { print $"($pass),($row)" }
}

def run-case [folder: path, trial: record]: nothing -> nothing {
    let probe = $trial.probe
    try {
        mkdir $folder
        for action in [load read] {
            let result = ^$probe $action $folder $trial.engine $trial.size | complete
            if $result.exit_code != 0 { error make --unspanned $result.stderr }
            $result.stdout | write-rows $trial.pass
        }
    } finally {
        rm --recursive --force $folder
    }
}

def compare [work: path, diagnostics: closure]: nothing -> nothing {
    let target = $env.CARGO_TARGET_DIR? | default ($work | path join build) | path expand
    try { cd $work } catch {|err| error make --unspanned $"Cannot enter ($work): ($err.msg)" }
    for action in [test build] {
        let run = cargo $action --release --all-targets --target-dir $target | complete
        do $diagnostics $run
        if $run.exit_code != 0 { error make --unspanned $"Cargo ($action) failed" }
    }
    run-series $work ($target | path join release research-db)
}

def run-series [work: path, probe: path]: nothing -> nothing {
    print 'pass,engine,n,case,first_ms,p50_ms,p95_ms,bytes,rss_kib,hwm_kib,returned'
    mut engines = [sqlite duckdb both]
    for pass in 1..3 {
        for size in [100 200 1000 10000] {
            for engine in $engines {
                let folder = $work | path join $"case-($pass)-($size)-($engine)"
                run-case $folder {
                    probe: $probe
                    pass: $pass
                    engine: $engine
                    size: $size
                }
            }
        }
        $engines = $engines | skip 1 | append ($engines | first)
    }
}

def main []: nothing -> nothing {
    if ($env.DUCKDB_LIB_DIR? | is-empty) {
        error make --unspanned "Set DUCKDB_LIB_DIR to the directory of libduckdb.so"
    }
    let work = mktemp --directory
    # Keep Cargo diagnostics separate from CSV rows on stdout.
    let diagnostics = {|run| print --stderr $run.stderr $run.stdout }
    try {
        prepare-db $work
        compare $work $diagnostics
    } finally {
        rm --recursive --force $work
    }
}
