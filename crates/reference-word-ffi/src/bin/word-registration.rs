//! Developer-only opt-in registration of the sibling Word probe DLL.
#![forbid(unsafe_code)]

#[cfg(all(windows, target_arch = "x86_64"))]
fn main() -> std::io::Result<()> {
    scrinium_word::registration::run()
}

#[cfg(not(all(windows, target_arch = "x86_64")))]
fn main() -> std::io::Result<()> {
    Err(std::io::Error::other(
        "Requires Windows x64 and 64-bit Word.",
    ))
}
