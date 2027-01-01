# Keep formatting, linting and fixes on the same first-party Python files.
def main [action: string]: nothing -> nothing {
    cd ($env.FILE_PWD | path dirname --num-levels 2)
    let files = git ls-files --cached --others --exclude-standard -z -- 'scripts/*.py' 'tests/*.py' 'crates/*.py' 'experiments/*.py' | complete
    if $files.exit_code != 0 { error make --unspanned $files.stderr }
    let targets = $files.stdout | split row (char nul) | compact --empty | where { $in | path exists }
    if ($targets | is-empty) { error make --unspanned "No Python files found" }
    match $action {
        format => { ruff format --no-cache --check ...$targets }
        write => { ruff format --no-cache ...$targets }
        lint => { ruff check --no-cache ...$targets }
        fix => { ruff check --no-cache --fix ...$targets }
        _ => { error make --unspanned "Expected format, write, lint or fix" }
    }
}
