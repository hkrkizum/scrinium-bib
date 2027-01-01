use super::*;

#[test]
fn quarto_html_tolerates_script_and_style_void_elements_but_keeps_real_links() -> Result {
    let raw = r##"<!doctype html><head><meta charset="utf-8">
    <script>if(a < b){console.log("x")}</script>
    <style>.foo { width: 50% }</style></head>
    <body><br><span data-cites="a"><a role="doc-biblioref" href="#ref-a">A</a></span>
    <div class="csl-entry" id="ref-a">Alpha&nbsp;<i>&amp;</i> Beta</div></body>"##;
    let titles = Titles::from([("a".into(), "Alpha & Beta".into())]);
    parse_html(raw)?.verify(&[vec!["a"]], &titles)
}

#[test]
fn html_anchors_and_unique_entries_are_required() -> Result {
    let valid = r##"<span data-cites="a"><a role="doc-biblioref" href="#ref-a">A</a></span>
    <span data-cites="b"><a role="doc-biblioref" href="#ref-b">B</a></span>
    <div class="csl-entry" id="ref-a">Alpha <span>title</span></div>
    <div class="csl-entry" id="ref-b">Beta</div>"##;
    let titles = Titles::from([
        ("a".into(), "Alpha title".into()),
        ("b".into(), "Beta".into()),
    ]);
    let check = |text: &str| parse_html(text)?.verify(&[vec!["a"], vec!["b"]], &titles);
    check(valid)?;
    for (old, new) in [
        ("#ref-a", "#ref-b"),
        ("id=\"ref-b\"", "id=\"ref-a\""),
        ("Beta", "Alpha title"),
        ("Beta", "Beta @study2024a"),
        ("Beta", "Beta Beta"),
    ] {
        assert!(check(&valid.replacen(old, new, 1)).is_err(), "{old}");
    }
    Ok(())
}

#[test]
fn opaque_docx_bookmarks_require_unambiguous_titles() -> Result {
    let titles = Titles::from([("a".into(), "First".into()), ("b".into(), "Second".into())]);
    let doc = format!(
        r#"<w:document xmlns:w="{W}">
    <w:p><w:hyperlink w:anchor="_01"/><w:t>&#x3002;</w:t></w:p>
    <w:bookmarkStart w:name="_01"/><w:p><w:pPr><w:pStyle w:val="Bibliography"/></w:pPr><w:t>First</w:t></w:p>
    <w:bookmarkStart w:name="_02"/><w:p><w:pPr><w:pStyle w:val="Bibliography"/></w:pPr><w:t>Second</w:t></w:p></w:document>"#
    );
    let check = |s: &str| parse_docx(s, &titles)?.verify(&[vec!["a"]], &titles);
    check(&doc)?;
    for (old, new) in [
        ("First", "First Second"),
        ("_01", "_02"),
        ("First", "@unknown"),
        ("&#x3002;", ""),
        ("Second", "First"),
    ] {
        assert!(check(&doc.replacen(old, new, 1)).is_err());
    }
    Ok(())
}

#[test]
fn compare_every_occurrence_and_preserve_article_numbers() -> Result {
    let mut expected = vec!["group2025"; 3];
    expected.extend(["study2024a"; 6]);
    expected.extend(["study2024b"; 6]);
    let tree =
        json!({"nested":[expected.iter().map(|e|json!({"citationId":e})).collect::<Vec<_>>()]});
    continuations(&tree, &expected)?;
    assert!(continuations(&tree, &expected[..14]).is_err());
    assert!(continuations(&json!([]), &expected).is_err());
    let mut values = json!([{"id":"study2024a","number":"e12345"},{"id":"study2024b","number":"e12345","issue":"3","page":"85-90"}]);
    locators(&values, true)?;
    values[1]["number"] = Value::Null;
    assert!(locators(&values, true).is_err());
    locators(&values, false)?;
    values[0]["issue"] = json!("3");
    assert!(locators(&values, false).is_err());
    Ok(())
}
