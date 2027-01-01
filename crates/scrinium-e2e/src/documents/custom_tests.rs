use super::*;

#[test]
fn prefix_must_be_valid_even_when_the_xpath_has_the_same_typo() -> Result {
    let mut parts = fixture();
    let body = parts.get_mut(MAIN).ok_or("missing document")?;
    *body = body.replace("xmlns:s=", "xmlns:!s=").replace("/s:", "/!s:");
    assert!(check(&package(parts)?).is_err());
    Ok(())
}

#[test]
fn resaved_renumbered_and_split_runs() -> Result {
    let original = package(fixture())?;
    let rewritten = fixture()
        .into_iter()
        .map(|(name, text)| {
            (
                name.replace("1.xml", "7.xml"),
                text.replace("1.xml", "7.xml")
                    .replace("rId1", "rId9")
                    .replace("[1]</w:t>", "[</w:t></w:r><w:r><w:t>1]</w:t>")
                    .replace("xmlns:s=", "xmlns:cite=")
                    .replace("/s:", "/cite:")
                    .replace("xmlns:w=", "xmlns:doc=")
                    .replace("w:", "doc:"),
            )
        })
        .collect();
    let saved = package(rewritten)?;
    assert_ne!(original, saved);
    check(&saved)?;
    check(&original)
}

#[test]
fn paste_is_rejected_until_undone() -> Result {
    let mut parts = fixture();
    let text = parts.get_mut(MAIN).ok_or("missing document")?;
    let first = text
        .split_once("<w:p>")
        .and_then(|(_, p)| p.split_once("</w:p>"))
        .ok_or("missing paragraph")?
        .0;
    let insertion = format!("<w:p>{first}</w:p><w:sectPr/>");
    *text = text.replace("<w:sectPr/>", &insertion);
    assert!(check(&package(parts.clone())?).is_err());
    let text = parts.get_mut(MAIN).ok_or("pasted document")?;
    *text = text.replace(&insertion, "<w:sectPr/>");
    check(&package(parts)?)
}

#[test]
fn edited_or_incomplete_bindings_fail_closed() -> Result {
    for (part, old, new) in [
        (MAIN, "scrinium:a2", "scrinium:a1"),
        (MAIN, "[1]", "[9]"),
        (MAIN, "scrinium:b1", "scrinium:unknown"),
        (MAIN, ITEM, "{99999999-1111-2222-3333-444444444444}"),
        (MAIN, "s:site[1]", "s:site[2]"),
        (DATA, r#"id="b1""#, r#"id="b2""#),
        (DATA, r#"version="1""#, r#"version="2""#),
        (DATA, "Cloud atlas", "Changed"),
        (MAIN, "s:site[1]", "site[1]"),
        ("[Content_Types].xml", "customXmlProperties", "wrong"),
        (DATA, "[1]", "[9]"),
        (PROPS, ITEM, "missing"),
        (
            "word/_rels/document.xml.rels",
            "customXml/item1.xml",
            "customXml/gone.xml",
        ),
        (
            "customXml/_rels/item1.xml.rels",
            "itemProps1.xml",
            "gone.xml",
        ),
        ("_rels/.rels", "Target=", r#"TargetMode="External" Target="#),
        (MAIN, "xmlns:s=", "xmlns:other="),
        (MAIN, "<w:document", "<!DOCTYPE doc><w:document"),
    ] {
        let mut parts = fixture();
        let text = parts.get_mut(part).ok_or("missing trial part")?;
        assert!(text.contains(old), "{part} {old}");
        *text = text.replacen(old, new, 1);
        assert!(check(&package(parts)?).is_err(), "{part} {old}");
    }
    Ok(())
}

#[test]
fn duplicate_zip_names_and_large_parts_are_rejected() -> Result {
    let mut edited = package(Parts::from([
        ("a.xml".into(), "<a/>".into()),
        ("b.xml".into(), "<b/>".into()),
    ]))?;
    for i in 0..edited.len() - 4 {
        if edited[i..].starts_with(b"b.xml") {
            edited[i] = b'a'
        }
    }
    assert!(Package::open(&edited).is_err());
    let mut parts = fixture();
    parts.insert(MAIN.into(), "x".repeat(1024 * 1024));
    assert!(check(&package(parts)?).is_err());
    Ok(())
}
