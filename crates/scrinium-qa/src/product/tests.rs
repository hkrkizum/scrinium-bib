use super::*;

const APP: &str = "0:scrinium-bib v1.0.0 (/src/scrinium-bib)
1:reference-runtime v1.0.0 (/src/reference-runtime)
2:renderer v1.0.0
3:font v2.0.0";
const LINUX: &str = "0:scrinium-bib v1.0.0 (/src/scrinium-bib)
1:reference-runtime v1.0.0 (/src/reference-runtime)
2:renderer v1.0.0
3:font v2.0.0
2:editor v1.0.0 (https://example.invalid/editor#abcde)
3:font v1.0.0
1:renderer v1.0.0 (*)";
const APPROVED: &str = r#"
[font]
linux = ["1.0.0", "2.0.0"]
reason = "The editor still requires font 1 until the next major release."
"#;

#[test]
fn shared_dependencies_and_exact_indirect_exceptions_pass() -> Result<()> {
    verify("", APP, APP)?;
    verify(APPROVED, LINUX, APP)?;
    verify(
        &APPROVED.replace("font", "3d-font"),
        &LINUX.replace("font", "3d-font"),
        APP,
    )?;
    Ok(())
}

#[test]
fn approvals_are_exact_for_each_target_and_reject_stale_or_changed_sets() {
    for (linux, windows) in [(APP, LINUX), (LINUX, LINUX), (APP, APP)] {
        assert!(verify(APPROVED, linux, windows).is_err());
    }
    assert!(verify("", LINUX, APP).is_err());
    assert!(verify(APPROVED, &LINUX.replace("font v2", "font v3"), APP).is_err());
    let extra = format!("{LINUX}\n1:third v1.0.0\n2:font v3.0.0");
    assert!(verify(APPROVED, &extra, APP).is_err());
}

#[test]
fn direct_versions_must_agree_even_when_the_indirect_pair_is_approved() {
    let conflict = format!("{APP}\n2:font v1.0.0\n1:font v2.0.0 (*)");
    assert!(verify(APPROVED, &conflict, APP).is_err());
    let new_crate = LINUX.replace("2:renderer v1.0.0", "2:renderer v1.0.0 (/src/renderer)");
    let other_direct = format!("{new_crate}\n1:font v1.0.0");
    assert!(verify(APPROVED, &other_direct, APP).is_err());
    let linux = format!("{APP}\n2:codec v1.0.0");
    let windows = format!("{APP}\n1:codec v2.0.0");
    assert!(verify("", &linux, &windows).is_err());
}

#[test]
fn malformed_trees_missing_products_and_empty_approvals_fail_closed() {
    for bad in [
        "",
        "0:scrinium-bib v1.0.0 (/src/scrinium-bib)",
        &APP.replace("0:scrinium-bib", "0:unrelated"),
        &APP.replace("2:renderer", "3:renderer"),
        &format!("{APP}\n{APP}"),
        &format!("{APP}\n2:font v2.0.0 (https://example.invalid/font#aaa)"),
        &format!("{APP}\nnot cargo output"),
    ] {
        assert!(verify("", bad, APP).is_err(), "{bad}");
    }
    for invalid in [
        "[font]\nreason='unused'",
        "[font]\nlinux=['1.0.0','2.0.0']\nreason=' '",
        "[font]\nlinux=['1.0.0','2.0.0','2.0.0']\nreason='repeated'",
        "[font]\nlinux=['*']\nreason='wildcard'",
        "[font]\nlinx=['1.0.0','2.0.0']\nreason='typo'",
    ] {
        assert!(verify(invalid, LINUX, APP).is_err());
    }
}
