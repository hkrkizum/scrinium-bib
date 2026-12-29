# Keep the Windows-only dependencies out of the Nix environment.
def main [
    --word-e2e # Also operate desktop Word in a local, interactive Windows session.
    --only-live # Skip the offline suite when invoking word:e2e directly.
]: nothing -> nothing {
    let windows = $nu.os-info.name == windows
    let python = if $windows { 'python' } else { 'python3' }
    if $only_live and not $word_e2e {
        error make --unspanned "Use --only-live with --word-e2e."
    }
    if not $only_live {
        try {
            ^$python -B -m unittest discover -s tests -p 'test_word_*.py'
        } catch {|err|
            error make --unspanned $"Office-free Word tests failed: ($err.msg)"
        }
    }
    if not $word_e2e { return }
    if ($env.CI? | is-not-empty) or ($env.GITHUB_ACTIONS? | is-not-empty) {
        error make --unspanned "Word E2E cannot run in CI."
    }
    try {
        if $windows {
            python -B tests/run_word_e2e.py --word-e2e
        } else if ($env.WSL_INTEROP? | is-not-empty) and ($env.SCRINIUM_WORD_PYTHON? | is-not-empty) {
            let windows_python = $env.SCRINIUM_WORD_PYTHON
            let script = wslpath -w ("tests/run_word_e2e.py" | path expand) | str trim
            ^$windows_python -B $script --word-e2e
        } else {
            error make --unspanned "Word E2E requires Windows or WSL with SCRINIUM_WORD_PYTHON."
        }
    } catch {|err|
        error make --unspanned $"Word E2E failed: ($err.msg)"
    }
}
