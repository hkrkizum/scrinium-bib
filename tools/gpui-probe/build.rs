fn main() -> Result<(), embed_resource::CompilationResult> {
    println!("cargo:rerun-if-changed=build.rs");
    if cfg!(feature = "library") && std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
    {
        println!("cargo:rerun-if-changed=scrinium-icon.rc");
        println!("cargo:rerun-if-changed=../../assets/scrinium-bib.ico");
        embed_resource::compile_for("scrinium-icon.rc", ["scrinium-bib"], embed_resource::NONE)
            .manifest_required()?;
    }
    Ok(())
}
