#!/usr/bin/env -S nu --no-config-file

# Start a development shell, check the flake, or print its store path for direnv.
def --wrapped main [
    ...args: string # Optional mode (default, desktop, cross, check, flake-path) and Nix arguments.
]: nothing -> nothing {
    let mode = $args | get --optional 0 | default default
    let options = match $mode {
        "default" | "desktop" | "cross" | "check" | "flake-path" => {
            $args | skip 1
        }
        "-c" | "--command" => { $args }
        _ => {
            print --stderr "Usage: ./scripts/dev.nu [default|desktop|cross] [-c command ...] or ./scripts/dev.nu check|flake-path"
            exit 2
        }
    }

    # Use a path flake to bypass Git SHA-256 detection and exclude private data.
    let flake = mktemp --directory
    try {
        cd ($env.FILE_PWD | path dirname)
        mkdir ($flake | path join nix) ($flake | path join scripts)
        cp flake.nix flake.lock rust-toolchain.toml $flake
        cp nix/dev-tools.nix nix/mille.nix ($flake | path join nix)
        cp scripts/check-setup.nu scripts/welcome.nu ($flake | path join scripts)

        if $mode == flake-path {

            # Give identical inputs the same path across direnv reloads.
            nix store add --name source $flake
        } else if $mode == check {
            nix flake check --no-update-lock-file $"path:($flake)" ...$options
        } else {
            let shell = if $mode in [desktop cross] { $mode } else { "default" }
            nix develop --no-update-lock-file $"path:($flake)#($shell)" ...$options
        }
    } finally {
        rm --recursive $flake
    }
}
