fn main() -> Result<(), String> {
    println!("cargo:rerun-if-changed=build.rs");
    if cfg!(feature = "library") {
        for input in [
            "Cargo.lock",
            "Cargo.toml",
            "notices.py",
            "supplemental.json",
            "../../LICENSE",
            "../../third_party/zbus/LICENSE",
            "../../crates/reference-citation/assets/NOTICE.txt",
        ] {
            println!("cargo:rerun-if-changed={input}");
        }
        if cfg!(feature = "word") {
            println!("cargo:rerun-if-changed=../../crates/reference-word-ffi/Cargo.lock");
            println!("cargo:rerun-if-changed=../../crates/reference-word-ffi/Cargo.toml");
        }
        let status = std::process::Command::new("python3")
            .arg("notices.py")
            .status()
            .map_err(|error| error.to_string())?;
        if !status.success() {
            return Err("Cannot generate license catalog".into());
        }
    }
    if cfg!(feature = "library") && std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
    {
        println!("cargo:rerun-if-changed=scrinium-icon.rc");
        println!("cargo:rerun-if-changed=../../assets/scrinium-bib.ico");
        embed_resource::compile_for("scrinium-icon.rc", ["scrinium-bib"], embed_resource::NONE)
            .manifest_required()
            .map_err(|error| format!("{error:?}"))?;
    }
    Ok(())
}
