# Credentials and user libraries are unnecessary for these public artifacts.
export def verify-file [file: path, expected: string]: nothing -> nothing {
    if ($file | path type) != file or $expected !~ '^[a-f0-9]{64}$' {
        error make --unspanned $"Invalid input or checksum: ($file)"
    }
    let digest = sha256sum -- $file | split words | first
    if $digest != $expected { error make --unspanned $"SHA-256 mismatch: ($file)" }
}

# This is used only by the manual test. CI setup never parses documentation.
export def verify-manual [cfg: record, guide: string]: nothing -> nothing {
    for item in [$cfg.model $cfg.tokenizer] {
        let url = $"https://huggingface.co/($cfg.repository)/resolve/($cfg.revision)/($item.file)"
        let checksum = $"($item.sha256)  ($item.file | path basename)"
        if $url not-in $guide or $checksum not-in $guide {
            error make --unspanned $"Stale installation instructions: ($item.file)"
        }
    }
}

def download [url: string, temp: path]: nothing -> nothing {
    if not ($url | str starts-with https://) { error make --unspanned "Expected HTTPS" }
    # Open a fresh output stream for each retry. Partial bytes must never
    # become the prefix of the next attempt.
    let start = date now
    for attempt in 1..3 {
        try {
            curl --fail --silent --show-error --location --proto =https --proto-redir =https --connect-timeout 15 --max-time 240 $url out> $temp
            return
        } catch {|err|
            if $attempt == 3 or ((date now) - $start) >= 500sec { error make $err.raw }
            if ($temp | path exists) { rm $temp }
            let backoff = $attempt * 1sec
            sleep $backoff
        }
    }
}

def acquire [asset: record, dest: path]: nothing -> nothing {
    let digest = $asset.sha256
    let url = $asset.url
    if not ($dest | path exists) {
        let temp = $"($dest).(random uuid).partial"
        try {
            download $url $temp
            verify-file $temp $digest
            mv $temp $dest
        } finally {
            if ($temp | path exists) { rm $temp }
        }
    }
    verify-file $dest $digest
}

# Prepare validated inputs; never cache an unpacked executable.
def main []: nothing -> nothing {
    print "Usage: external.nu quarto | rten"
}

def "main rten" []: nothing -> nothing {
    try {
        let cfg = open qa/external.toml
        let cache = "target/qa-external" | path expand
        let weights = $cache | path join rten
        mkdir $weights

        let base = $"https://huggingface.co/($cfg.repository)/resolve/($cfg.revision)"
        acquire ($cfg.model | insert url $"($base)/($cfg.model.file)?download=true") ($weights | path join model.onnx)
        acquire (
            $cfg.tokenizer
            | insert url $"($base)/($cfg.tokenizer.file)?download=true"
        ) ($weights | path join tokenizer.json)
        let manifest = "crates/scrinium-bib/Cargo.toml"
        cargo build --locked --manifest-path $manifest --features library --bin scrinium-bib
        let output = cargo metadata --locked --no-deps --format-version 1 --manifest-path $manifest | from json | get target_directory
        let binary = $output | path join debug scrinium-bib
        with-env {SCRINIUM_TEST_RTEN: $weights SCRINIUM_RTEN_CANDIDATE: $binary} { mise run library:verify-model }
    } catch {|err| error make --unspanned $err.msg }
}

def "main quarto" []: nothing -> nothing {
    try {
        let cfg = open qa/external.toml
        let cache = "target/qa-external" | path expand
        mkdir $cache

        let ver = $cfg.quarto.version
        let name = $"quarto-($ver)-linux-amd64.tar.gz"
        let archive = $cache | path join $name
        acquire (
            $cfg.quarto
            | insert url $"https://github.com/quarto-dev/quarto-cli/releases/download/v($ver)/($name)"
        ) $archive
        let tmp = mktemp --directory
        try {
            tar --extract --gzip --file $archive --directory $tmp --strip-components=1
            let bin = $tmp | path join bin quarto
            let version = ^$bin --version | str trim
            if $version != $ver { error make --unspanned $"Quarto version mismatch: ($version)" }
            with-env {QUARTO_BIN: $bin} { mise run test:quarto }
        } finally {
            rm --recursive $tmp
        }
    } catch {|err| error make --unspanned $err.msg }
}
