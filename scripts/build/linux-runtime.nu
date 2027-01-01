# The release uses GNU/Linux's dynamic loader so GPUI can load graphics drivers.
# Keep keyboard handling in the executable. Share libxcb with Mesa: using
# separate XCB implementations for a single connection can crash Vulkan.
export def check-abi [dynamic: string, versions: string]: nothing -> nothing {
    let allowed = [libxcb.so.1 libgcc_s.so.1 libm.so.6 libc.so.6 ld-linux-x86-64.so.2]
    let needed = $dynamic | lines | where $it =~ '\(NEEDED\)'
    let libs = $needed | parse --regex '\[(?<lib>[^\]]+)\]' | get lib
    let unknown = $libs | where $it not-in $allowed
    if ($libs | length) != ($needed | length) or "libc.so.6" not-in $libs or "libxcb.so.1" not-in $libs or ($unknown | is-not-empty) {
        error make --unspanned $"Unexpected Linux shared libraries: ($libs | str join ', ')"
    }
    let glibc = $versions | lines | parse --regex 'Name: GLIBC_(?<abi>\S+)' | get abi
    if ($glibc | is-empty) {
        error make --unspanned "No glibc versions found"
    }
    for abi in $glibc {
        let version = $abi | parse --regex '^2\.(?<minor>[0-9]+)(?:\.[0-9]+)?$'
        if ($version | is-empty) or ($version.0.minor | into int) > 35 {
            error make --unspanned $"Linux release exceeds Ubuntu 22.04 ABI: GLIBC_($abi)"
        }
    }
}

# Keep retries on a seekable file and preserve the archive bytes exactly.
def fetch [url: string, dest: path]: nothing -> nothing {
    let options = [
        --fail
        --silent
        --show-error
        --location
        --proto
        =https
        --retry
        3
        --max-time
        180
        --output
        $dest
    ]
    let response = curl ...$options $url | complete
    if $response.exit_code != 0 {
        error make --unspanned $"Cannot download ($url): ($response.stderr | str trim)"
    }
}

# Fetch only checked inputs. No package installation or maintainer scripts.
def verified [url: string, digest: string]: nothing -> string {
    if $digest !~ '^[a-f0-9]{64}$' { error make --unspanned "Malformed Ubuntu input hash" }
    let cache = "target/linux-downloads" | path expand
    let file = [$cache $digest] | path join
    try {
        if not ($file | path exists) {
            mkdir $cache
            let download = mktemp --tmpdir-path $cache
            try {
                fetch $url $download
                if (open --raw $download | hash sha256) != $digest {
                    error make --unspanned $"Checksum mismatch for ($url)"
                }
                mv $download $file
            } finally {
                if ($download | path exists) { rm $download }
            }
        }
        if (open --raw $file | hash sha256) != $digest {
            error make --unspanned $"Bad cached file: ($file)"
        }
    } catch {|err|
        error make --unspanned $"Cannot verify Ubuntu input ($url): ($err.msg)"
    }
    $file
}

# Build a Jammy sysroot and the static keyboard clients used for the Linux release.
export def prepare-runtime [root: path]: nothing -> nothing {
    try {
        let mirror = "https://snapshot.ubuntu.com/ubuntu/20250101T000000Z"
        let lock = "scripts/build/ubuntu-22.04.sha256"
        let inputs = open --raw $lock | lines
        let packages = $inputs | parse "{sha} {deb}"
        if ($packages | length) != ($inputs | length) or ($packages | is-empty) {
            error make --unspanned "Malformed Ubuntu input list"
        }
        for item in $packages {
            let package = verified $"($mirror)/($item.deb)" $item.sha
            dpkg-deb --extract $package $root
        }
        # The Jammy package uses an absolute loader symlink which would resolve
        # against the build host when following libc.so's linker script.
        ln -sfn ../lib/x86_64-linux-gnu/ld-linux-x86-64.so.2 ($root | path join lib64 ld-linux-x86-64.so.2)

        let lib = $root | path join usr lib x86_64-linux-gnu
        let client = $root | path join static
        mkdir $client
        cp ($lib | path join libxcb-xkb.a) $client
        # Ubuntu does not ship static xkbcommon archives. Only build the two
        # client libraries, using the normal desktop's XKB and compose data paths.
        let source = verified https://xkbcommon.org/download/libxkbcommon-1.7.0.tar.xz 65782f0a10a4b455af9c6baab7040e2f537520caa2ec2092805cdfd36863b247
        tar -xJf $source -C $root
        let build = $root | path join build
        with-env {
            CC: /usr/bin/gcc
            CC_FOR_BUILD: /usr/bin/gcc
            CFLAGS: $"-B/usr/bin/ --sysroot=($root)"
            LDFLAGS: $"-B/usr/bin/ --sysroot=($root)"
            PKG_CONFIG: /usr/bin/pkg-config
            PKG_CONFIG_PATH: ""
            PKG_CONFIG_LIBDIR: $"($lib)/pkgconfig:($root)/usr/share/pkgconfig"
            PKG_CONFIG_SYSROOT_DIR: $root
        } {
            meson setup $build ($root | path join libxkbcommon-1.7.0) --prefix=/usr --buildtype=release --default-library=static --wrap-mode=nodownload -Denable-x11=true -Denable-wayland=false -Denable-tools=false -Denable-docs=false -Denable-xkbregistry=false -Denable-bash-completion=false
            ninja -C $build libxkbcommon.a libxkbcommon-x11.a
        }
        cp ($build | path join libxkbcommon.a) ($build | path join libxkbcommon-x11.a) $client
    } catch {|err|
        error make --unspanned $"Cannot prepare Ubuntu sysroot: ($err.msg)"
    }
}
