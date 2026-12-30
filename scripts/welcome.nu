def library-version [name: string]: nothing -> string {
    let result = pkg-config --modversion $name | complete
    if $result.exit_code == 0 {
        $result.stdout | str trim
    } else {
        "-"
    }
}

def main []: nothing -> nothing {
    let profile = $env.SCRINIUM_PROFILE? | default default
    let host = if $nu.os-info.kernel_version =~ '(?i)wsl2' { "WSL2" } else { "Linux" }
    # Read pinned crate versions without resolving or building the GPU probe.
    let probe = try {
        open --raw crates/scrinium-bib/Cargo.lock
        | from toml
        | get package
        | where name in [gpui wgpu]
        | select name version
        | transpose --as-record --header-row
    } catch {
        {}
    }
    let rust = try {
        rustc --version | parse "rustc {number} {build}" | get 0.number
    } catch {
        "-"
    }
    let python = try {
        python3 --version | str replace "Python " ""
    } catch {
        "-"
    }
    mut versions = {
        Rust: $rust
        Python: $python
        SQLite: (library-version sqlite3)
        Nu: (version).version
        GPUI: ($probe.gpui? | default "-")
        wgpu: ($probe.wgpu? | default "-")
    }
    if $profile == desktop {
        $versions = $versions | merge {
            Vulkan: (library-version vulkan)
            Wayland: (library-version wayland-client)
        }
    }

    let sky = ansi {fg: "#7AA2F7" attr: b}
    let mint = ansi {fg: "#73DACA" attr: b}
    let gold = ansi {fg: "#E0AF68" attr: b}
    let reset = ansi reset
    let books = [
        $"($sky) ___($mint) ___ ($gold)    __"
        $"($sky)|===($mint)|   |($gold)   / /"
        $"($sky)|   ($mint)|---|($gold)  / / "
        $"($sky)|   ($mint)|   |($gold) / /  "
        $"($sky)|___($mint)|___|($gold)/_/   "
    ]
    let width = (term size).columns
    let title = $"($sky)scrinium-bib($reset)  /  ($mint)($profile)($reset)  /  ($host)"
    let columns = if $width >= 42 { 2 } else { 1 }
    let grid = $versions
    | items {|name, value|
            $"($mint)($name | fill --width 8)($reset)($value | fill --width 12)"
        }
    | chunks $columns
    | each { str join | str trim --right }
    let legend = $"($gold)mise run($reset)  tasks     ($gold)mise run QA($reset)  checks"
    let rows = [
        $title
        ...$grid
        (if $columns == 2 { $legend } else { $"($gold)mise run($reset)  tasks" })
    ]
    let lines = $rows | enumerate | each {|row|
        if $width >= 60 {
            let spine = $books | get --optional $row.index | default "               "
            $"  ($spine)($reset)   ($row.item)"
        } else {
            $row.item
        }
    }
    let banner = $lines | str join (char nl)
    if ($env.NO_COLOR? | is-not-empty) or $env.TERM? == dumb or not (is-terminal --stdout) {
        print ($banner | ansi strip)
    } else {
        print $banner
    }
}
