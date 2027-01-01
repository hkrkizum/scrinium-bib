use scrinium_e2e::{
    distribution,
    environment::{Profile, Result},
};
use std::{fs, path::Path};

#[test]
fn attribution_uses_all_style_and_locale_sources() -> Result {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/reference-citation/assets");
    distribution::run(&["attribution".into(), root.display().to_string()])?;
    let profile = Profile::new()?;
    let file = profile.root().join("NOTICE.txt");
    fs::copy(root.join("NOTICE.txt"), &file)?;
    let args = ["attribution".into(), profile.root().display().to_string()];
    assert!(distribution::run(&args).is_err());
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        if entry
            .path()
            .extension()
            .is_some_and(|e| e == "csl" || e == "xml")
        {
            fs::copy(entry.path(), profile.root().join(entry.file_name()))?;
        }
    }
    distribution::run(&args)?;
    let original = fs::read_to_string(&file)?;
    for s in [
        "CC BY-SA 3.0",
        "  author: ",
        "  translator: ",
        "clipboard-win 5.5.0",
    ] {
        assert!(original.contains(s), "{s}");
        fs::write(&file, original.replace(s, "omitted"))?;
        assert!(distribution::run(&args).is_err(), "{s}");
    }
    Ok(())
}

#[test]
fn validation_rejects_an_empty_or_ambiguous_package_and_unknown_commands() -> Result {
    let profile = Profile::new()?;
    let root = profile.root().display().to_string();
    let args = ["bundle".into(), root.clone()];
    assert!(distribution::run(&args).is_err());
    fs::write(profile.root().join("scrinium-bib"), b"")?;
    fs::write(profile.root().join("desktop-qa"), b"")?;
    assert!(distribution::run(&args).is_err());
    assert!(distribution::run(&["unknown".into(), root]).is_err());
    assert!(distribution::run(&[]).is_err());
    Ok(())
}
