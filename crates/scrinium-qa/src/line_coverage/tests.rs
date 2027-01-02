use super::*;
use std::fs;

#[test]
fn test_code_cannot_hide_missed_product_lines() -> Result<()> {
    let source = r##"pub fn sample(value: i8) -> i8 {
    #[cfg(test)]
    trace(value);
    if value > 0 {
        value
    } else {
        value.saturating_sub(1)
    }
}
#[cfg(test)]
fn trace(value: i8) { let _ = value; }
#[cfg(any(test, feature = "test-support"))]
fn helper() -> i8 { 1 }
#[cfg(any(test, windows))]
pub fn shipped() -> i8 { 2 }
#[test]
fn outside() { assert_eq!(sample(helper()), 1); }
#[cfg(test)]
mod tests {
    fn extra() -> i8 { 2 }
    proptest::proptest! {
        #[test] fn generated(i in 1..40i8) { assert_eq!(sample(i), i); }
    }
    #[test] #[ignore] fn ignored() { assert_eq!(sample(2), 2); }
}
"##;
    let lines = filter(
        source,
        [
            (3, 1),
            (5, 1),
            (7, 0),
            (11, 1),
            (13, 1),
            (15, 0),
            (17, 1),
            (20, 1),
            (22, 1),
            (24, 0),
        ],
    )?;
    assert_eq!(lines, [(5, true), (7, false), (15, false)].into());
    Ok(())
}

#[test]
fn conditional_methods_macros_fields_and_mixed_lines() -> Result<()> {
    let source = r##"#[cfg(test)]
thread_local! { static N: u8 = 1; }
struct A {
    #[cfg(test)] n: u8,
}
impl A {
    #[cfg(all(unix, test))] fn test_only(&self) {}
    #[cfg(any(debug_assertions, test))] fn keep(&self) {}
    fn make() -> A {
        let _tag = "#[test]";
        A {
            #[cfg(test)] n: 0,
        }
    }
}
fn kept() {} #[test] fn inline() {}
proptest! { #[test] fn property(v in 0..1) {} }
"##;
    let lines = filter(
        source,
        [
            (2, 1),
            (4, 1),
            (7, 1),
            (8, 1),
            (10, 1),
            (12, 1),
            (16, 0),
            (17, 1),
        ],
    )?;
    assert_eq!(lines, [(8, true), (10, true), (16, false)].into());
    Ok(())
}

#[test]
fn lcov_uses_physical_lines_and_rejects_partial_or_inconsistent_records() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("crates/a/src/lib.rs");
    fs::create_dir_all(root.path().join("crates/a/src"))?;
    fs::write(
        &path,
        "fn one() {}\nfn two() {}\n#[test] fn t() { one(); }\n",
    )?;
    let parse = |data: &str| {
        read(
            root.path(),
            &format!("SF:{}\nFNF:3\nFNH:2\n{data}", path.display()),
        )
    };
    let valid = "DA:1,2\nDA:2,0\nDA:3,1\nLF:4\nLH:2\nend_of_record\n";
    let files = parse(valid)?;
    assert_eq!(
        files[0]["summary"]["lines"],
        serde_json::json!({"count":2, "covered":1})
    );
    assert_eq!(files[0]["missed"], serde_json::json!([2]));
    for bad in [
        valid.replace("end_of_record", ""),
        valid.replace("DA:1,2", "DA:0,1"),
        valid.replace("DA:1,2", "DA:99,1"),
        valid.replace("DA:1,2", "DA:1,-1"),
        valid.replace("DA:1,2", "DA:2,1"),
        valid.replace("DA:1,2", "SF:elsewhere"),
        valid.replace("LF:4", "LF:bad"),
        valid.replace("LH:2", "LH:5"),
        "LF:4\nLH:2\nend_of_record\n".into(),
    ] {
        assert!(parse(&bad).is_err(), "{bad}");
    }
    fs::write(&path, "fn bad {")?;
    assert!(parse(valid).is_err());
    Ok(())
}
