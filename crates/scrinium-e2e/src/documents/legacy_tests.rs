use super::*;
use crate::documents::{Parts, package};

const A: &str = "Aster: A fictional study of blue bookmarks";
const B: &str = "Birch: A fictional survey of paper maps";
const TAGS: [&str; 3] = ["SCR1_2", "SCR2", "SCR1_2"];
const DATA: &str = "customXml/item7.xml";

fn field(code: &str, text: &str) -> String {
    let (c, d) = code.split_at(4);
    let (a, b) = text.split_at(9);
    format!(
        r#"<w:sdt><w:sdtContent>
<w:r><w:fldChar w:fldCharType="begin"/></w:r>
<w:r><w:instrText>{c}</w:instrText></w:r><w:r><w:instrText>{d}</w:instrText></w:r>
<w:r><w:fldChar w:fldCharType="separate"/></w:r>
<w:r><w:t>{a}</w:t></w:r><w:r><w:t>{b}</w:t></w:r>
<w:r><w:fldChar w:fldCharType="end"/></w:r>
</w:sdtContent></w:sdt>"#
    )
}

fn fixture(extra: bool, list: &str) -> Parts {
    let mut fields = String::new();
    for (tag, text) in TAGS.into_iter().zip([A, B, A]) {
        fields.push_str(&field(&format!(r#" CITATION "{tag}" \l 1041 "#), text));
    }
    fields.push_str(&field(r" BIBLIOGRAPHY \* MERGEFORMAT ", list));
    let mut items = String::new();
    for (key, title) in [("SCR1_2", A), ("SCR2", B), ("SCR1", A)]
        .into_iter()
        .take(if extra { 3 } else { 2 })
    {
        items.push_str(&format!(
            "<b:Source><b:Tag>{key}</b:Tag><b:Title>{title}</b:Title></b:Source>"
        ));
    }
    Parts::from([
        (MAIN.into(),format!(r#"<w:document xmlns:w="{W}"><w:body><w:p>{fields}</w:p></w:body></w:document>"#)),
        ("word/_rels/document.xml.rels".into(),r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/customXml" Target="../customXml/item7.xml"/></Relationships>"#.into()),
        (DATA.into(),format!(r#"<b:Sources xmlns:b="{BIB}">{items}</b:Sources>"#)),
    ])
}

#[test]
fn split_fields_and_formatted_titles() -> Result {
    let saved = fixture(
        false,
        &format!(
            "{}. {A}",
            B.to_uppercase().replace(" PAPER", "\u{a0}  PAPER")
        ),
    );
    let report = inspect(&package(saved)?)?;
    assert_eq!(report["status"], "PASS");
    assert_eq!(report["tags"], json!(TAGS));
    assert_eq!(report["rendered"], json!({"Aster":1,"Birch":1}));
    Ok(())
}

#[test]
fn duplicate_titles_and_uncited_sources_are_independent() -> Result {
    for (extra, dup) in [(true, true), (true, false), (false, true)] {
        let saved = fixture(extra, &format!("{A} {B} {}", if dup { A } else { "" }));
        let report = inspect(&package(saved)?)?;
        assert_eq!(report["status"], "FAIL");
        assert_eq!(report["uncited"], usize::from(extra));
        assert_eq!(report["rendered"]["Aster"], 1 + usize::from(dup));
        let issues = report["issues"].as_array().ok_or("issues")?;
        assert_eq!(issues.contains(&json!("document_source_set")), extra);
        assert_eq!(issues.contains(&json!("bibliography_titles")), dup);
    }
    Ok(())
}

#[test]
fn partial_trials() -> Result {
    for n in 0..=3 {
        let sources = TAGS
            .iter()
            .zip([A, B, A])
            .take(n)
            .map(|(&k, v)| (k.to_string(), v.to_string()))
            .collect();
        let tags = TAGS[..n].iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let report = check_state(&tags, &sources, &[], &"ABA"[..n], false)?;
        assert_eq!(report["status"], "PASS");
        assert_eq!(report["citations"], n);
        assert_eq!(report["sources"], n.min(2));
    }
    Ok(())
}

#[test]
fn missing_swapped_or_extra_results() -> Result {
    let sources = BTreeMap::from([("SCR1_2".into(), A.into()), ("SCR2".into(), B.into())]);
    let tags = TAGS.map(String::from);
    let lists = [format!("{A}{B}")];
    for (seq, map, display, want) in [
        (&tags[..2], &sources, lists.as_slice(), true),
        (
            &["SCR2".into(), "SCR1_2".into(), "SCR1_2".into()],
            &sources,
            &lists,
            true,
        ),
        (
            &tags,
            &BTreeMap::from([("SCR1_2".into(), B.into()), ("SCR2".into(), A.into())]),
            &lists,
            true,
        ),
        (&tags, &sources, &[A.into()], true),
        (&tags, &sources, &[], true),
        (&tags, &sources, &[A.into(), B.into()], true),
        (
            &["SCR1_2".into(), "SCR2".into(), "SCR1".into()],
            &BTreeMap::from([
                ("SCR1_2".into(), A.into()),
                ("SCR2".into(), B.into()),
                ("SCR1".into(), A.into()),
            ]),
            &lists,
            true,
        ),
        (&tags, &sources, &lists, false),
    ] {
        assert_eq!(
            check_state(seq, map, display, "ABA", want)?["status"],
            "FAIL"
        );
    }
    assert!(check_state(&tags, &sources, &lists, "AB", true).is_err());
    Ok(())
}

#[test]
fn reject_corrupt_packages_edited_fields_and_detached_lists() -> Result {
    assert!(inspect(b"broken").is_err());
    for (part, old, new) in [
        (DATA, "<b:Sources", "<!DOCTYPE doc><b:Sources"),
        (DATA, "SCR2", "scr1_2"),
        ("word/_rels/document.xml.rels", "item7.xml", "item1.xml"),
        (
            "word/_rels/document.xml.rels",
            "Target=",
            r#"TargetMode="External" Target="#,
        ),
        (
            MAIN,
            r#"w:fldCharType="begin""#,
            r#"w:fldCharType="begin" w:fldLock="1""#,
        ),
        (MAIN, "separate", "begin"),
        (MAIN, "</w:p>", "</w:p><w:ins/>"),
        (MAIN, " CIT", " FOO"),
        (MAIN, "</w:body>", ""),
        (MAIN, "end", "separate"),
    ] {
        let mut parts = fixture(false, &format!("{A} {B}"));
        let text = parts.get_mut(part).ok_or("bad trial part")?;
        assert!(text.contains(old));
        *text = text.replacen(old, new, 1);
        assert!(inspect(&package(parts)?).is_err(), "{part} {old}");
    }
    Ok(())
}

#[test]
fn only_single_citation_and_bibliography_fields() -> Result {
    assert_eq!(citation_tag(" CITATION SCR1_2 ")?, Some("SCR1_2"));
    assert_eq!(
        citation_tag(r#" citation "SCR2" \l 1041 \* MERGEFORMAT "#)?,
        Some("SCR2")
    );
    assert_eq!(citation_tag(r" BIBLIOGRAPHY \l 1033 ")?, None);
    for code in [
        r"CITATION SCR1 \m SCR2",
        "ADDIN EN.CITE",
        "CITATION",
        "CITATION \"SCR1",
        "BIBLIOGRAPHY2",
    ] {
        assert!(citation_tag(code).is_err(), "{code}");
    }
    Ok(())
}
