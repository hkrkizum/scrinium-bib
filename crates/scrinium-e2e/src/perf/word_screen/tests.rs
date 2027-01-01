use super::*;
use std::io::{Cursor, Read};

#[test]
fn formats_match_paragraph_for_paragraph_including_explicit_breaks() -> Result {
    for revised in [false, true] {
        let mut texts = vec![];
        for (kind, part, marker) in [
            (Format::Docx, "word/document.xml", "w:pageBreakBefore"),
            (Format::Odt, "content.xml", "text:style-name=\"Next\""),
        ] {
            let bytes = sample(kind, 10, revised)?;
            let mut archive = zip::ZipArchive::new(Cursor::new(bytes))?;
            let mut xml = String::new();
            archive.by_name(part)?.read_to_string(&mut xml)?;
            assert_eq!(xml.matches(marker).count(), 9);
            let doc = roxmltree::Document::parse(&xml)?;
            let paragraphs = doc
                .descendants()
                .filter(|n| n.is_element() && n.tag_name().name() == "p")
                .map(|node| {
                    node.descendants()
                        .filter(|n| {
                            n.is_text()
                                && (kind == Format::Odt
                                    || n.parent_element()
                                        .is_some_and(|e| e.tag_name().name() == "t"))
                        })
                        .filter_map(|n| n.text())
                        .collect::<String>()
                })
                .collect::<Vec<_>>();
            assert_eq!(paragraphs.len(), 4 + 1 + 9 + 60);
            assert_eq!(paragraphs[4].starts_with("After save"), revised);
            texts.push(paragraphs);
        }
        assert_eq!(texts[0], texts[1]);
    }
    Ok(())
}

#[test]
fn rank_and_retention_match_the_existing_memory_series() -> Result {
    assert_eq!(distribution(&json!([1]))?["p95_ms"], 1.);
    let reversed = (1..=30).rev().collect::<Vec<i64>>();
    assert_eq!(distribution(&json!(reversed))?["p95_ms"], 29.);
    let warm = [100, 125, 160, 190]
        .into_iter()
        .chain([240, 241, 240, 242].repeat(3))
        .collect::<Vec<_>>();
    let report = retention(&json!(warm), &json!(vec![0; 16]))?;
    assert_eq!(report["pattern"], "stable");
    assert_eq!(report["tail_drift_mib"], 0.);
    assert_eq!(report["children_after_close"], false);
    let growth = retention(&json!((50..82).collect::<Vec<i64>>()), &json!(vec![0; 32]))?;
    assert_eq!(growth["pattern"], "growing");
    assert!(growth["tail_drift_mib"].as_f64().is_some_and(|v| v > 0.));
    for series in [
        json!(vec![100; 10]),
        json!([vec![Some(100); 19], vec![None]].concat()),
    ] {
        assert_eq!(
            retention(&series, &json!(vec![0; 20]))?["pattern"],
            "insufficient"
        );
    }
    let varied = json!([[100; 8].as_slice(), &[140; 4], &[100; 4]].concat());
    assert_eq!(
        retention(&varied, &json!(vec![0; 16]))?["pattern"],
        "variable"
    );
    assert_eq!(
        retention(
            &json!(vec![90; 20]),
            &json!([vec![0; 19], vec![1]].concat())
        )?["children_after_close"],
        true
    );
    Ok(())
}

#[test]
fn original_save_navigation_and_zoom_require_distinct_visible_ink() -> Result {
    for (kind, x, top, lead, zoom) in [
        (Format::Docx, 72, 113, 200, 146),
        (Format::Odt, 11, 53, 104, 221),
    ] {
        let check = |spots: &[(usize, usize)]| {
            detect(kind, |left, top, _, _| Ok(spots.contains(&(left, top))))
        };
        assert_eq!(check(&[])?, None);
        assert_eq!(check(&[(x, top)])?, None);
        assert_eq!(check(&[(x, top), (x, lead)])?, Some(View::Original));
        assert_eq!(
            check(&[(x, top), (x, lead), (x + 160, lead)])?,
            Some(View::Revised)
        );
        assert_eq!(check(&[(x + 190, top)])?, Some(View::NextPage));
        assert_eq!(
            check(&[(24, zoom), (x + 190, top)])?,
            Some(View::ActualSize)
        );
    }
    assert!(!ink(&[0, 0, 145]));
    assert!(ink(&[255, 255, 144]));
    Ok(())
}

#[test]
fn reject_partial_or_empty_measurements_before_opening_a_display() -> Result {
    for args in [
        vec![],
        vec!["app", "--pages", "9"],
        vec!["app", "--idle", "0"],
        vec!["app", "--saves", "0"],
        vec!["app", "--cycles", "0"],
        vec!["app", "--pages"],
        vec!["app", "--unknown"],
    ] {
        assert!(Options::parse(&args.into_iter().map(String::from).collect::<Vec<_>>()).is_err());
    }
    let defaults = Options::parse(&["app".into()])?;
    assert_eq!(defaults.saves, 3);
    assert_eq!(defaults.pages, [10, 100]);
    let odt = Options::parse(
        &[
            "app",
            "--odt",
            "--allocator-control",
            "--fixture-binary",
            "fixture",
            "--pages",
            "100",
        ]
        .map(String::from),
    )?;
    assert_eq!(odt.kind, Format::Odt);
    assert_eq!(odt.pages, [100]);
    assert!(odt.allocator);
    assert_eq!(odt.fixture, Path::new("fixture"));
    Ok(())
}

#[test]
fn release_builds_preserve_unavailable_subscription_counts() -> Result {
    let root = tempfile::tempdir()?;
    let file = root.path().join("trace");
    let initial = lifetime(&file)?;
    let release = resources(initial, initial, 1, 0, 0)?;
    assert_eq!(release["subscriptions"], 0);
    assert!(release["remaining_subscriptions"].is_null());
    fs::write(&file, "+subscription\n-subscription\n")?;
    let done = lifetime(&file)?;
    assert_eq!(
        resources(initial, done, 1, 0, 0)?["remaining_subscriptions"],
        0
    );
    assert_eq!(
        resources(initial, done, 1, 1, 2)?["remaining_subscriptions"],
        1
    );
    assert!(resources(initial, done, 2, 0, 0)?["remaining_subscriptions"].is_null());
    fs::write(&file, "unknown event\n")?;
    assert!(lifetime(&file).is_err());
    Ok(())
}

#[test]
fn only_attach_to_the_settled_floating_preview() {
    let expected = "WINDOW=42\nX=50\nY=60\nWIDTH=540\nHEIGHT=730\nSCREEN=0";
    assert!(positioned(expected));
    assert!(!positioned("WINDOW=43\nX=0\nY=19\nWIDTH=1600\nHEIGHT=890"));
    for field in ["X=50", "Y=60", "WIDTH=540", "HEIGHT=730"] {
        assert!(!positioned(&expected.replace(field, &format!("{field}0"))));
        assert!(!positioned(&expected.replace(field, "")));
    }
}
