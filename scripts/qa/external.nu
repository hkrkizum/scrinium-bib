use ../build/desktop.nu [prepare-desktop host-output]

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

# Reuse pinned archives only after checking their content.
export def acquire [asset: record, dest: path]: nothing -> nothing {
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
    print "Usage: external.nu quarto | rten | verify"
}

# Keep the Full feature graph for the external check. A separately supplied
# binary must still be verifiable without building the desktop stack.
export def model-targets [--product]: nothing -> list<string> {
    if $product {
        [
            '-p'
            reference-runtime
            '-p'
            reference-inference
            '-p'
            reference-pdf
            '-p'
            scrinium-bib
            '--all-targets'
        ]
    } else {
        ['-p' reference-runtime '--lib']
    }
}

def "main verify" [
    --product # Reuse the package and feature set compiled by product:check
]: nothing -> nothing {
    let weights = $env.SCRINIUM_TEST_RTEN?
    let binary = $env.SCRINIUM_RTEN_CANDIDATE?
    if ($weights | is-empty) or ($binary | is-empty) {
        error make --unspanned "Set SCRINIUM_TEST_RTEN and SCRINIUM_RTEN_CANDIDATE to absolute paths."
    }
    for file in [
        $binary
        ($weights | path join model.onnx)
        ($weights | path join tokenizer.json)
    ] {
        if ($file | path type) != file {
            error make --unspanned $"Missing local input: ($file)"
        }
    }
    let targets = model-targets --product=$product
    # A single union filter can still succeed if one of the cases is missing.
    for name in [
        rten_candidate_round_trip
        rten_real_graph_is_single_input_and_repeatable_when_requested
    ] {
        let filter = 'package(=reference-runtime) & test(=services::semantic::tests::' + $name + ')'
        try {
            cargo nextest run --locked ...$targets --ignore-default-filter --no-tests fail --success-output immediate -E $filter
        } catch {|err| error make $err.raw }
    }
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
        prepare-desktop
        cargo build --locked --manifest-path $manifest --features library --bin scrinium-bib
        let binary = host-output | path join debug scrinium-bib
        with-env {SCRINIUM_TEST_RTEN: $weights SCRINIUM_RTEN_CANDIDATE: $binary} { main verify --product }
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
