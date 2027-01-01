const template = path self probe.rs.in

# Generate a stand-alone experiment with pinned direct dependencies.
export def prepare-db [work: path]: nothing -> nothing {
    mkdir ($work | path join src)
    cp $template ($work | path join src/main.rs)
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
}

def compare [work: path]: nothing -> nothing {
    let target = $env.CARGO_TARGET_DIR? | default ($work | path join build) | path expand
    cd $work
    for action in [test build] {
        let run = cargo $action --release --all-targets --target-dir $target | complete
        print --stderr $run.stderr $run.stdout
        if $run.exit_code != 0 { error make --unspanned $"Cargo ($action) failed" }
    }
    let probe = $target | path join release research-db
    print 'pass,engine,n,case,first_ms,p50_ms,p95_ms,bytes,rss_kib,hwm_kib,returned'
    mut engines = [sqlite duckdb both]
    for pass in 1..3 {
        for size in [100 200 1000 10000] {
            for engine in $engines {
                let folder = $work | path join $"case-($pass)-($size)-($engine)"
                mkdir $folder
                for action in [load read] {
                    let result = ^$probe $action $folder $engine $size | complete
                    if $result.exit_code != 0 { error make --unspanned $result.stderr }
                    for row in ($result.stdout | lines) { print $"($pass),($row)" }
                }
                rm --recursive $folder
            }
        }
        $engines = $engines | skip 1 | append $engines.0
    }
}

def main []: nothing -> nothing {
    if ($env.DUCKDB_LIB_DIR? | is-empty) {
        error make --unspanned "Set DUCKDB_LIB_DIR to the directory of libduckdb.so"
    }
    let work = mktemp --directory
    try {
        prepare-db $work
        compare $work
    } catch {|err|
        rm --recursive --force $work
        error make --unspanned $err.msg
    }
    rm --recursive --force $work
}
