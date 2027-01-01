use super::*;
use serde_json::json;
fn names(args: &[&str]) -> Names {
    args.iter().map(|s| (*s).to_string()).collect()
}

fn layer(name: &str, path: &str) -> Layer {
    Layer {
        name: name.into(),
        paths: vec![path.into()],
        dependency_mode: "opt-in".into(),
        external_mode: "opt-in".into(),
        allow: Default::default(),
        external_allow: Default::default(),
    }
}

#[test]
fn every_file_needs_one_nonempty_distinct_layer_and_explicit_opt_in() {
    let files = ["src/main.rs".to_owned(), "src/bin/check.rs".to_owned()];
    let app = layer("app", "src/**");
    assert!(owners(&[], &files).is_err());
    assert!(owners(&[app.clone(), layer("tool", "src/main.rs")], &files).is_err());
    assert!(owners(std::slice::from_ref(&app), &[]).is_err());
    assert!(
        owners(
            &[layer("app", "src/main.rs"), layer("app", "src/bin/**")],
            &files
        )
        .is_err()
    );
    let mut invalid = app.clone();
    invalid.external_mode = "opt-out".to_owned();
    assert!(owners(&[invalid], &files).is_err());
    let mut invalid = app.clone();
    invalid.allow.insert("unreviewed".into());
    assert!(owners(&[invalid], &files).is_err());
    let mut file = layer("app", "src/main.rs");
    let mut tool = layer("tool", "src/bin/**");
    file.allow.insert("tool".into());
    tool.allow.insert("app".into());
    assert!(owners(&[file, tool], &files).is_err());
    assert_eq!(
        owners(&[app], &files).map(|files| files.len()).ok(),
        Some(2)
    );
}

#[test]
fn target_dev_and_build_dependencies_must_be_reviewed_separately() -> Result<()> {
    let manifest: Manifest = toml::from_str(
        r#"
        [package]
        name = "app"
        [target.'cfg(windows)'.dependencies]
        same-file = "1"
        [dev-dependencies]
        test-only = "1"
        [build-dependencies]
        build = "1"
    "#,
    )?;
    let mut allowed = Dependencies {
        src: names(&["same_file"]),
        tests: names(&["test_only"]),
        build: names(&["build"]),
    };
    check_dependencies(&manifest, &allowed)?;
    allowed.src.insert("test_only".into());
    assert!(check_dependencies(&manifest, &allowed).is_err());
    allowed.src.clear();
    assert!(check_dependencies(&manifest, &allowed).is_err());
    allowed.src = names(&["same_file"]);
    allowed.tests.clear();
    assert!(check_dependencies(&manifest, &allowed).is_err());
    allowed.tests.insert("test_only".into());
    allowed.build.clear();
    assert!(check_dependencies(&manifest, &allowed).is_err());
    Ok(())
}

#[test]
fn module_cycles_inside_one_layer_and_unapproved_edges_are_rejected() -> Result<()> {
    let graph = Graph::from([("parser".into(), Names::new()), ("io".into(), Names::new())]);
    let edge = |origin: &str, target: &str| {
        json!({
            "origin":{"id":format!("sample::sample::{origin}")},
            "target":{"id":format!("sample::sample::{target}")},
            "evidence":[{"kind":"call","description":"item::read"}]
        })
    };
    let down = edge("parser", "parser::item");
    let mut up = edge("parser::item", "parser");
    up["evidence"] = json!([{"kind":"re-export","description":"super::Item"},{"kind":"path","description":"super"}]);
    assert_eq!(
        check_modules("sample", &[down.clone(), up.clone()], &graph)?,
        1
    );
    up["evidence"][1]["description"] = json!("super::Context");
    assert!(check_modules("sample", &[down, up], &graph).is_err());
    assert!(check_modules("sample", &[edge("parser", "io")], &graph).is_err());
    assert!(check_modules("sample", &[], &graph).is_err());
    assert!(check_modules("sample", &[json!({})], &graph).is_err());
    Ok(())
}

#[test]
fn unknown_missing_duplicate_or_incomplete_reports_are_rejected() {
    let expected = [
        "workspace-cycles".to_owned(),
        "sample-edges".to_owned(),
        "service-cycles".to_owned(),
    ];
    let mut report = json!({"report":{"analysis_diagnostics":[],"rule_results":[
        {"rule_id":"workspace-cycles","violations":[]},
        {"rule_id":"sample-edges","violations":[{"origin":"parser"}]},
        {"rule_id":"service-cycles","violations":[]}
    ]}});
    assert!(rules(&report, &expected[..2]).is_err());
    assert!(rules(&report, &expected).is_ok());
    let mut unknown = expected.clone();
    unknown[2] = "desktop-acyclic".into();
    assert!(rules(&report, &unknown).is_err());
    unknown[2] = "sample-edges".into();
    assert!(rules(&report, &unknown).is_err());
    report["report"]["analysis_diagnostics"] = json!(["unresolved"]);
    assert!(rules(&report, &expected).is_err());
    report["report"]["analysis_diagnostics"] = json!([]);
    report["report"]["rule_results"][2]["violations"] = json!(["cycle"]);
    assert!(rules(&report, &expected).is_err());
    report["report"]["rule_results"][2]["violations"] = json!([]);
    report["report"]["rule_results"][0]["violations"] = json!(["cycle"]);
    assert!(rules(&report, &expected).is_err());
    report["report"]["rule_results"][0] = report["report"]["rule_results"][1].clone();
    assert!(rules(&report, &expected).is_err());
}

#[test]
fn cfg_specific_ffi_and_hidden_lint_exceptions_are_rejected() -> Result<()> {
    let guards = Safety::new()?;
    let forbidden = "unsafe";
    for source in [
        format!("#[allow({forbidden}_code)]\nmod abi;"),
        format!("{forbidden} {{ invoke() }}"),
        format!("#![allow({forbidden}_code)]"),
        format!("{forbidden} impl Sync for Object {{}}"),
        format!("#[allow(clippy::undocumented_{forbidden}_blocks)]"),
        format!("#[cfg_attr(windows, allow({forbidden}_code))]"),
        format!("#[expect({forbidden}_op_in_unsafe_fn)]"),
        format!("extern \"C\" {{ {forbidden} fn run(); }}"),
    ] {
        assert!(
            guards
                .source("crates/reference-word-ffi/src/abi.rs", &source)
                .is_err()
        );
    }
    guards.source("src/lib.rs", "#![forbid(unsafe_code)]")?;
    let bad: Manifest = toml::from_str("[workspace.lints.rust]\nunsafe_code = 'deny'")?;
    assert!(guards.manifest("Cargo.toml", &bad).is_err());
    let inherited: Manifest = toml::from_str("[lints]\nworkspace = true")?;
    guards.manifest("crates/test/Cargo.toml", &inherited)?;
    assert!(
        guards
            .manifest("examples/test/Cargo.toml", &inherited)
            .is_err()
    );
    Ok(())
}
