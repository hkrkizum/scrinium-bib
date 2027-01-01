# Verify the toolchain and exercise FTS5 without touching a library on disk.
def main [
    --desktop # Also check the native libraries for the Linux window backends.
]: nothing -> nothing {
    try {
        rustc --version
        cargo --version
        cargo clippy --version
        cargo nextest --version
        rustfmt --version
        rust-analyzer --version
        python3 --version
    } catch {|err|
        error make --unspanned $"Development tool check failed: ($err.msg)"
    }

    let sqlite = pkg-config --modversion sqlite3 | str trim
    let result = sqlite3 -batch -bail -init /dev/null :memory: "
        CREATE VIRTUAL TABLE refs USING fts5(title, tokenize='trigram');
        INSERT INTO refs VALUES ('日本語の文献管理'), ('Another title');
        SELECT rowid FROM refs WHERE refs MATCH '文献管';
    " | complete
    if $result.exit_code != 0 or ($result.stdout | str trim) != "1" {
        error make --unspanned $"SQLite FTS5 trigram search failed: ($result.stderr)"
    }
    print $"SQLite ($sqlite) with FTS5 trigram is ready."

    if $desktop {
        pkg-config --print-errors --exists fontconfig wayland-client xcb xkbcommon xkbcommon-x11 vulkan egl
        if (fc-list :lang=ja family | is-empty) {
            error make --unspanned "Fontconfig found no Japanese font"
        }
        print "Linux desktop libraries found. Run mise run gpu:info to inspect Vulkan devices."
    }
}
