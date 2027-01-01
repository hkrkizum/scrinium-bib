# Use the same nonempty set of first-party inputs for all Ruff operations.
def run-ruff [...options: string]: nothing -> nothing {
    try {
        cd ($env.FILE_PWD | path dirname --num-levels 2)
        let files = git ls-files --cached --others --exclude-standard -z -- 'scripts/*.py' 'tests/*.py' 'crates/*.py' 'experiments/*.py' | complete
        if $files.exit_code != 0 { error make --unspanned $files.stderr }
        let targets = $files.stdout | split row (char nul) | compact --empty | where { $in | path exists }
        if ($targets | is-empty) { error make --unspanned "No Python files found" }
        ruff ...$options --no-cache ...$targets
    } catch {|err| error make $err.raw }
}

def main []: nothing -> nothing {
    print --stderr "Expected format, write, lint or fix"
    exit 1
}
def "main format" []: nothing -> nothing { run-ruff format '--check' }
def "main write" []: nothing -> nothing { run-ruff format }
def "main lint" []: nothing -> nothing { run-ruff check }
def "main fix" []: nothing -> nothing { run-ruff check '--fix' }
