# Collect files from the repository root. Keep each glob and path as one argument.
def documents [config: record]: nothing -> list<string> {
    if ($config.extensions | is-empty) {
        error make --unspanned "Specify at least one extension in scripts/yomiyasu.toml."
    }
    let extensions = $config.extensions | each {|ext| $"--extension=($ext)" }
    let excludes = $config.exclude | each {|glob| $"--exclude=($glob)" }
    let files = fd --type file --print0 ...$extensions ...$excludes | complete
    if $files.exit_code != 0 { error make --unspanned $files.stderr }
    $files.stdout | split row (char nul) | compact --empty | path relative-to . | sort
}

def main [
    --list # Print the files selected by the configuration without running the linter.
    --details # Show individual findings even when they do not fail the check.
]: nothing -> nothing {
    let config = try {
        cd ($env.FILE_PWD | path dirname)
        open scripts/yomiyasu.toml
    } catch {|err|
        error make --unspanned $"Cannot load scripts/yomiyasu.toml: ($err.msg)"
    }
    let files = documents $config
    if $list {
        for file in $files { print $file }
        return
    }

    let linter = ".agents/skills/yomiyasu/scripts/yomiyasu_lint.py"
    mut status = 0
    for file in $files {
        let result = python3 -B $linter --json --fail-on $config.fail_on -- $file | complete
        # Exit 1 denotes findings. Input and tool failures have no JSON report.
        if $result.exit_code not-in [0 1] {
            print --stderr $"($file): ($result.stderr)"
            exit $result.exit_code
        }
        let report = try {
            $result.stdout | from json
        } catch {|err|
            error make --unspanned $"Invalid yomiyasu output for ($file): ($err.msg)"
        }
        let counts = $report.counts
        print $"($file): ($counts.error) error, ($counts.warn) warn, ($counts.info) info"
        if $details or $result.exit_code == 1 {
            for item in $report.findings {
                print $"($file):($item.line): [($item.severity)] ($item.rule) ($item.message)"
            }
        }
        if $result.exit_code == 1 { $status = 1 }
    }
    print $"yomiyasu: ($files | length) files checked."
    exit $status
}
