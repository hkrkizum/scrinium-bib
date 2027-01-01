use super::*;
use serde_json::json;

#[test]
fn only_a_visible_window_on_the_expected_process_and_library_is_ours() {
    let title = "Scrinium Bib - C:/Temp/test.sqlite3";
    assert!(selected(123, title, true, 123, "test.sqlite3"));
    assert!(!selected(123, title, true, 321, "test.sqlite3"));
    assert!(!selected(123, title, true, 123, "other.sqlite3"));
    assert!(!selected(123, title, false, 123, "test.sqlite3"));
    assert!(!selected(123, "test.sqlite3", true, 123, "test.sqlite3"));
}

#[test]
fn report_separates_resident_bytes_from_committed_bytes() -> Result {
    let rows = json!([
        [120 * 1048576, 151 * 1048576],
        [80 * 1048576, 160 * 1048576],
        [100 * 1048576, 140 * 1048576]
    ]);
    let stats = report("startup", &rows, 3)?;
    assert_eq!(stats["median_working_set_mib"], 100.);
    assert_eq!(stats["peak_sampled_commit_mib"], 160.);
    assert!(report("startup", &json!([]), 0).is_err());
    assert!(report("startup", &rows, 2).is_err());
    assert!(report("startup", &json!([[1, null]]), 1).is_err());
    assert_eq!(
        report("idle", &json!([[1048576, 3], [2097152, 4]]), 2)?["median_working_set_mib"],
        1.5
    );
    Ok(())
}

#[test]
fn installer_requires_a_fresh_hosted_windows_x64_runner() {
    assert!(hosted(true, "true", "github-hosted", "X64"));
    assert!(!hosted(false, "true", "github-hosted", "X64"));
    assert!(!hosted(true, "false", "github-hosted", "X64"));
    assert!(!hosted(true, "true", "self-hosted", "X64"));
    assert!(!hosted(true, "true", "github-hosted", "ARM64"));
}

#[test]
fn mandatory_agreement_precedes_directory_and_actual_install() -> Result {
    let source = crate::distribution::source()?;
    let script = std::fs::read_to_string(source.join("scripts/release/windows-installer.nsi"))?;
    let license = std::fs::read_to_string(source.join("LICENSE"))?;
    validate_script(&script, &license)?;
    assert!(validate_script(&script, "missing").is_err());
    for edit in [
        script.replace("!define MUI_LICENSEPAGE_CHECKBOX", ""),
        script.replace("MUI_PAGE_DIRECTORY", "MUI_PAGE_INSTFILES"),
        script
            .replace("MUI_PAGE_INSTFILES", "tmp")
            .replace("MUI_PAGE_DIRECTORY", "MUI_PAGE_INSTFILES")
            .replace("tmp", "MUI_PAGE_DIRECTORY"),
    ] {
        assert!(validate_script(&edit, &license).is_err());
    }
    Ok(())
}

#[test]
fn registry_readback_must_include_version_location_and_quiet_uninstall() -> Result {
    let folder = Path::new("Programs").join("Scrinium Bib");
    let version = "0.5.2-rc.1";
    let uninstall = folder.join("uninstall.exe");
    let registry = json!({
        "DisplayName":"Scrinium Bib","DisplayVersion":version,
        "NumericVersion":"0.5.2.0","InstallLocation":folder,"DisplayIcon":folder.join("scrinium-bib.exe"),
        "UninstallString":format!("\"{}\"",uninstall.display()),
        "QuietUninstallString":format!("\"{}\" /S",uninstall.display())
    });
    verify_registration(&registry, &folder, version)?;
    for field in registry.as_object().ok_or("invalid registry")?.keys() {
        let mut modified = registry.clone();
        modified[field] = "mismatch".into();
        assert!(
            verify_registration(&modified, &folder, version).is_err(),
            "{field}"
        );
    }
    Ok(())
}
