# Keep the input path in errors even when a check runs from a temporary tree.
export def read-text [file: path]: nothing -> string {
    try { open --raw $file } catch {|err| error make --unspanned $"Cannot read text ($file): ($err.msg)" }
}

# Parse a TOML file and report the source path for decoding failures.
export def read-config [file: path]: nothing -> record {
    try {
        read-text $file | from toml
    } catch {|err|
        error make --unspanned $"Cannot read TOML ($file): ($err.msg)"
    }
}
