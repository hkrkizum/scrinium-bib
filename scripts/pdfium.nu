#!/usr/bin/env nu

# Stage a pinned, non-V8, non-XFA package with all redistribution notices.
# Fetch at setup time only. Use --archive for an offline staging machine.
def main [
    platform: string # Target operating system (linux or windows)
    output: path # Directory containing scrinium-bib or scrinium-bib.exe
    --archive: path # A pre-downloaded 8179 tgz
]: nothing -> nothing {
    let package = match $platform {
        linux => {
            name: "linux-x64"
            file: "lib/libpdfium.so"
            archive: "b4766a6bf2856efbcc6c3cc7d6ae9022bdc6bb36ddc1acdd92d1f1873f773f4b"
            binary: "2132a56ef078b6f27ba38849ac7ea13cac80f808e9f054dc5a8450075397a393"
        }
        windows => {
            name: "win-x64"
            file: "bin/pdfium.dll"
            archive: "836a77c9053f624839c66010cddea7b675628a36b8831d2330178bb169d241b6"
            binary: "b9324fe77556753e24443b8ff1d03b39a3aa01ccd6e56e7debb82922438e8965"
        }
        _ => { error make --unspanned "Expected linux or windows" }
    }
    let folder = $output | path expand | path join pdfium
    let filename = $package.file | path basename
    if ($folder | path exists) {
        let digest = try {
            open --raw ($folder | path join $filename) | hash sha256
        }
        let notices = $folder | path join licenses pdfium.txt | path exists
        if $digest != $package.binary or not $notices or not ($folder | path join LICENSE | path exists) {
            error make --unspanned "Unexpected or incomplete existing PDFium package"
        }
        return
    }
    try {
        mkdir $output
    } catch {|err|
        error make --unspanned $"Cannot create PDFium output directory: ($err.msg)"
    }
    let temp = ^mktemp -d ($output | path expand | path join .pdfium.XXXXXXXX) | str trim
    try {
        let tgz = $temp | path join pdfium.tgz
        if $archive != null {
            cp $archive $tgz
        } else {
            let url = $"https://github.com/bblanchon/pdfium-binaries/releases/download/chromium/8179/pdfium-($package.name).tgz"
            curl --fail --silent --show-error --location --retry 2 --output $tgz $url
        }
        if (open --raw $tgz | hash sha256) != $package.archive {
            error make --unspanned "PDFium archive checksum mismatch"
        }
        let stage = $temp | path join pdfium
        mkdir $stage
        tar -xzf $tgz -C $stage LICENSE licenses VERSION args.gn $package.file
        mv ($stage | path join $package.file) ($stage | path join $filename)
        if (open --raw ($stage | path join $filename) | hash sha256) != $package.binary {
            error make --unspanned "PDFium library checksum mismatch"
        }
        mv --no-clobber $stage $folder
    } finally {
        rm --recursive $temp
    }
}
