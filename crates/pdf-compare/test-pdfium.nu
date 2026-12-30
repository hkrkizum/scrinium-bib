# Validate reuse and failure modes against a disposable package copy.
def main [
    platform: string # Target operating system (linux or windows).
    source: path # Directory with a staged pdfium subdirectory.
]: nothing -> nothing {
    let root = mktemp --directory
    try {
        let pkg = $source | path join pdfium
        let damaged = $root | path join damaged.tgz
        let copy = $root | path join "test output"
        mkdir $copy
        "invalid archive" | save $damaged
        let rejected = nu --no-config-file crates/pdf-compare/pdfium.nu $platform $copy --archive $damaged | complete
        if $rejected.exit_code == 0 or ($copy | path join pdfium | path exists) {
            error make --unspanned "Invalid archive was published"
        }

        # Reuse must not need a second download, even with no usable archive.
        cp --recursive $pkg $copy
        nu --no-config-file crates/pdf-compare/pdfium.nu $platform $copy --archive $damaged
        let notice = $copy | path join pdfium licenses abseil.txt
        "incomplete" | save --force $notice
        let reused = nu --no-config-file crates/pdf-compare/pdfium.nu $platform $copy --archive $damaged | complete
        if $reused.exit_code == 0 or (open --raw $notice) != "incomplete" {
            error make --unspanned "Altered third-party notices were accepted or overwritten"
        }
    } finally {
        rm --recursive $root
    }
}
