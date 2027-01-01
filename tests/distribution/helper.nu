# Cross-compile the verifier separately from the staged application.
def main [
    platform: string # Build the isolated verifier for linux or windows.
]: nothing -> nothing {
    let target = match $platform {
        linux => "x86_64-unknown-linux-musl"
        windows => "x86_64-pc-windows-gnu"
        _ => { error make --unspanned "Expected linux or windows" }
    }
    let name = if $platform == linux { "desktop-qa" } else { "desktop-qa.exe" }
    let metadata = cargo metadata --locked --format-version 1 --no-deps | complete
    if $metadata.exit_code != 0 { error make --unspanned $metadata.stderr }
    try {
        let directory = $metadata.stdout | from json | get target_directory
        let binary = $directory | path join $target debug $name
        cargo build --locked --package scrinium-e2e --bin desktop-qa --target $target

        if $platform == linux {

            # The helper must work in both clean Ubuntu images without installing a runtime.
            let headers = readelf -lW $binary | collect
            let dynamic = readelf -dW $binary | collect
            if $headers =~ INTERP or $dynamic =~ NEEDED {
                error make --unspanned "The Linux verifier must be fully static"
            }
        } else {
            let imports = x86_64-w64-mingw32-objdump -p $binary
            | parse --regex 'DLL Name: (?P<dll>\S+)'
            | get dll
            | str lowercase
            if ($imports | is-empty) or ($imports | any {|name| $name =~ '^lib(?:gcc|stdc|winpthread)' }) {
                error make --unspanned $"Unexpected Windows verifier dependencies: ($imports)"
            }
        }

        let folder = "target/distribution-qa"
        if ($folder | path exists) and (ls --all $folder | is-not-empty) {
            error make --unspanned "Expected a clean verifier output folder"
        }
        mkdir $folder
        cp $binary ($folder | path join $name)
    } catch {|err| error make $err.raw }
}
