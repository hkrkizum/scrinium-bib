//! Build and inspect the content-control retention fixture, including saved copies.
#[cfg(test)]
use super::package;
use super::{Document, MAIN, MIB, Package, Parts, REL, Result, W, one};

const DATA: &str = "customXml/item1.xml";
const PROPS: &str = "customXml/itemProps1.xml";
const DS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/customXml";
const MIME: &str = "application/vnd.openxmlformats-officedocument.customXmlProperties+xml";
const SCHEMA: &str = "urn:scrinium:fixture:citations";
const ITEM: &str = "{A63BC038-C42E-442A-A774-CEBCA8AF6389}";
const SITES: [(&str, &str, &str); 3] = [("a1", "A", "[1]"), ("b1", "B", "[2]"), ("a2", "A", "[1]")];
const WORKS: [(&str, &str); 2] = [("A", "Cloud atlas"), ("B", "Rain atlas")];

fn relationships(part: &str) -> String {
    match part.rsplit_once('/') {
        Some((dir, name)) => format!("{dir}/_rels/{name}.rels"),
        None => format!("_rels/{part}.rels"),
    }
}

pub(super) fn fixture() -> Parts {
    let mut data = String::new();
    for (key, title) in WORKS {
        data.push_str(&format!(
            r#"<work id="{key}" title="{title}" author="Test Archive" year="2024"/>"#
        ));
    }
    let mut body = String::new();
    for (index, (key, work, text)) in SITES.iter().enumerate() {
        let n = index + 1;
        data.push_str(&format!(
            r#"<site id="{key}" work="{work}"><display>{text}</display></site>"#
        ));
        body.push_str(&format!(
            r#"<w:p><w:sdt><w:sdtPr>
<w:id w:val="{n}"/><w:tag w:val="scrinium:{key}"/>
<w:dataBinding w:storeItemID="{ITEM}" w:prefixMappings="xmlns:s='{SCHEMA}'"
 w:xpath="/s:citations[1]/s:site[{n}]/s:display[1]"/><w:text/></w:sdtPr>
<w:sdtContent><w:r><w:t>{text}</w:t></w:r></w:sdtContent></w:sdt></w:p>"#
        ));
    }
    word_parts(
        &body,
        Some((
            format!(r#"<citations xmlns="{SCHEMA}" version="1">{data}</citations>"#),
            format!(
                r#"<ds:datastoreItem xmlns:ds="{DS}" ds:itemID="{ITEM}"><ds:schemaRefs><ds:schemaRef ds:uri="{SCHEMA}"/></ds:schemaRefs></ds:datastoreItem>"#
            ),
        )),
    )
}

pub(super) fn word_parts(body: &str, custom: Option<(String, String)>) -> Parts {
    let link = |kind: &str, target: &str| {
        format!(
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="{REL}{kind}" Target="{target}"/></Relationships>"#
        )
    };
    let mut parts = Parts::new();
    let mut types = format!(
        r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/{MAIN}" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>"#
    );
    if let Some((data, props)) = custom {
        types.push_str(&format!(
            r#"<Override PartName="/{PROPS}" ContentType="{MIME}"/>"#
        ));
        parts.insert(
            relationships(MAIN),
            link("customXml", &format!("../{DATA}")),
        );
        parts.insert(
            relationships(DATA),
            link("customXmlProps", "itemProps1.xml"),
        );
        parts.insert(DATA.into(), data);
        parts.insert(PROPS.into(), props);
    }
    types.push_str("</Types>");
    parts.insert("[Content_Types].xml".into(), types);
    parts.insert(relationships(""), link("officeDocument", MAIN));
    parts.insert(
        MAIN.into(),
        format!(r#"<w:document xmlns:w="{W}"><w:body>{body}<w:sectPr/></w:body></w:document>"#),
    );
    parts
}

fn links(doc: &mut Package<'_>, part: &str, kind: &str) -> Result<Vec<String>> {
    let xml = doc.xml(&relationships(part), MIB - 1)?;
    let rels = Document::parse(&xml)?;
    let expected = format!("{REL}{kind}");
    let mut result = vec![];
    for r in rels
        .root_element()
        .children()
        .filter(|r| r.attribute("Type") == Some(&expected))
    {
        let target = r.attribute("Target").ok_or("Missing target")?;
        if r.attribute("TargetMode").is_some_and(|v| v != "Internal")
            || target.contains(['\\', ':'])
        {
            return Err("External relationship".into());
        }
        let mut path = part.split('/').collect::<Vec<_>>();
        path.pop();
        if target.starts_with('/') {
            path.clear()
        }
        for segment in target.split('/') {
            match segment {
                "" | "." => {}
                ".." => {
                    path.pop().ok_or("Relationship outside package")?;
                }
                s => path.push(s),
            }
        }
        result.push(path.join("/"));
    }
    Ok(result)
}

fn verify_binding(binding: roxmltree::Node<'_, '_>, index: usize) -> Result {
    if !binding
        .attribute((W, "storeItemID"))
        .is_some_and(|s| s.eq_ignore_ascii_case(ITEM))
    {
        return Err("Detached binding".into());
    }
    let mapping = binding
        .attribute((W, "prefixMappings"))
        .ok_or("Missing prefix declaration")?;
    let prefix = mapping
        .split_whitespace()
        .find_map(|part| {
            let (prefix, uri) = part.strip_prefix("xmlns:")?.split_once('=')?;
            let value = uri
                .strip_prefix('\'')
                .and_then(|s| s.strip_suffix('\''))
                .or_else(|| uri.strip_prefix('"')?.strip_suffix('"'))?;
            (!prefix.is_empty()
                && prefix
                    .chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '-'))
                && value == SCHEMA)
                .then_some(prefix)
        })
        .ok_or("Unbound XPath prefix")?;
    let path = format!("/{prefix}:citations[1]/{prefix}:site[{index}]/{prefix}:display[1]");
    if binding.attribute((W, "xpath")) != Some(&path) {
        return Err(format!("Changed XPath for site {index}").into());
    }
    Ok(())
}

fn verify_sites(body: Document<'_>, data: Document<'_>) -> Result {
    let root = data.root_element();
    if root.attribute("version") != Some("1") {
        return Err("Unsupported custom XML version".into());
    }
    let works = root
        .children()
        .filter(|n| n.has_tag_name((SCHEMA, "work")))
        .collect::<Vec<_>>();
    if works.len() != WORKS.len() {
        return Err("Unexpected work count".into());
    }
    for (work, (id, title)) in works.into_iter().zip(WORKS) {
        let attrs = [
            ("id", id),
            ("title", title),
            ("author", "Test Archive"),
            ("year", "2024"),
        ];
        if work.attributes().len() != attrs.len()
            || attrs.iter().any(|&(k, v)| work.attribute(k) != Some(v))
        {
            return Err(format!("Changed public fields for {id}").into());
        }
    }
    let sites = root
        .children()
        .filter(|n| n.has_tag_name((SCHEMA, "site")))
        .collect::<Vec<_>>();
    let controls = body
        .descendants()
        .filter(|n| n.has_tag_name((W, "sdt")))
        .collect::<Vec<_>>();
    if sites.len() != SITES.len() || controls.len() != SITES.len() {
        return Err("Missing or duplicate citation site".into());
    }
    for (index, ((control, site), (key, work, text))) in
        controls.into_iter().zip(sites).zip(SITES).enumerate()
    {
        let display = one(
            site.children()
                .filter(|n| n.has_tag_name((SCHEMA, "display"))),
            "mapped display",
        )?;
        if site.attribute("id") != Some(key)
            || site.attribute("work") != Some(work)
            || display.text() != Some(text)
        {
            return Err(format!("Wrong mapping for {key}").into());
        }
        let props = one(
            control.children().filter(|n| n.has_tag_name((W, "sdtPr"))),
            "sdtPr",
        )?;
        let tag = one(
            props.children().filter(|n| n.has_tag_name((W, "tag"))),
            "tag",
        )?;
        if tag.attribute((W, "val")) != Some(&format!("scrinium:{key}")) {
            return Err(format!("Wrong tag for {key}").into());
        }
        let binding = one(
            props
                .children()
                .filter(|n| n.has_tag_name((W, "dataBinding"))),
            "binding",
        )?;
        verify_binding(binding, index + 1)?;
        let content = one(
            control
                .children()
                .filter(|n| n.has_tag_name((W, "sdtContent"))),
            "content",
        )?;
        let visible = content
            .descendants()
            .filter(|n| n.has_tag_name((W, "t")))
            .filter_map(|n| n.text())
            .collect::<String>();
        if visible != text {
            return Err(format!("Edited visible text for {key}").into());
        }
    }
    Ok(())
}

pub(super) fn check(bytes: &[u8]) -> Result {
    let mut archive = Package::open(bytes)?;
    let main = one(links(&mut archive, "", "officeDocument")?, "main part")?;
    let body = archive.xml(&main, MIB - 1)?;
    let mut lists = vec![];
    for path in links(&mut archive, &main, "customXml")? {
        let xml = archive.xml(&path, MIB - 1)?;
        if Document::parse(&xml)?
            .root_element()
            .has_tag_name((SCHEMA, "citations"))
        {
            lists.push((path, xml))
        }
    }
    let (path, data) = one(lists, "citation list")?;
    let props = one(
        links(&mut archive, &path, "customXmlProps")?,
        "custom properties",
    )?;
    let override_name = format!("/{props}");
    let types = archive.xml("[Content_Types].xml", MIB - 1)?;
    let types = Document::parse(&types)?;
    let entry = one(
        types
            .root_element()
            .children()
            .filter(|n| n.attribute("PartName") == Some(&override_name)),
        "part override",
    )?;
    if entry.attribute("ContentType") != Some(MIME) {
        return Err("Incorrect part type".into());
    }
    let xml = archive.xml(&props, MIB - 1)?;
    let item = Document::parse(&xml)?;
    if !item
        .root_element()
        .attribute((DS, "itemID"))
        .is_some_and(|id| id.eq_ignore_ascii_case(ITEM))
    {
        return Err("Incorrect data store".into());
    }
    verify_sites(Document::parse(&body)?, Document::parse(&data)?)
}

#[cfg(test)]
#[path = "custom_tests.rs"]
mod tests;
