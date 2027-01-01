# Temporary comparison. Production suite IDs must never consume this output.
def main [
    binary: path # Absolute path of the product under test.
    runner: path # Cargo debug output directory.
    --trials: int = 10 # Matched pairs.
    --reports: path = "target/e2e" # Private report root.
]: nothing -> nothing {
    if $trials < 1 { error make --unspanned "At least one pair is required" }
    let dir = $reports | path join $"parity-(random uuid)"
    try { mkdir $dir } catch {|err| error make --unspanned $err.msg }
    let executable = $runner | path join desktop-qa
    print $"Reports ($dir)"
    let log = $dir | path join trials.txt
    let runs = 1..$trials
    | each {|i| {index: $i, name: pilot} }
    | append [
        {index: 0, name: pilot-wrong}
        {index: 0, name: pilot-timeout}
        {index: 0, name: pilot-exit}
    ]
    mut errors = []
    for entry in $runs {
        let order = if ($entry.index mod 2) == 1 { [python rust] } else { [rust python] }
        for engine in $order {
            let dest = $dir | path join $"($entry.index)-($engine)-($entry.name)"
            let result = do { ^$executable compare $engine $entry.name $binary $dest } | complete
            print --no-newline $result.stdout
            try {
                $result.stdout | save --append $log
            } catch {|err|
                error make --unspanned $err.msg
            }
            if $result.exit_code != 0 {
                print --stderr $result.stderr
                $errors ++= [$dest]
            }
        }
    }
    if ($errors | is-not-empty) { error make --unspanned $"Failed trials: ($errors)" }
}
