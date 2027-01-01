# nu-lint 1.9 reports warnings with a successful exit code. Keep all diagnostics visible.
def main [
    ...paths: path # Files or directories to pass to nu-lint
]: nothing -> nothing {
    if ($paths | is-empty) or not ($paths | all {|path| $path | path exists }) {
        error make --unspanned "Missing Nushell lint target"
    }
    let result = nu-lint check --format compact ...$paths | complete
    print --no-newline $result.stdout
    print --stderr --no-newline $result.stderr
    let diagnostics = [$result.stdout $result.stderr] | str join (char nl) | ansi strip
    if $result.exit_code != 0 or $diagnostics =~ '(?im):\d+:\d+:\s+(warning|error)\(' or $diagnostics =~ '(?im)(^|, )([1-9]\d*) (warning|error)\(s\)' {
        error make --unspanned "Nushell lint failed. Resolve every warning and error."
    }
}
