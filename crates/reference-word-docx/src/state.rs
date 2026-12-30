//! The snapshot is a separate, versioned custom XML part. Never infer field
//! ownership solely from this part. Verify the native Word sources as well.
use crate::{
    docx::{CONTENT, RELS},
    fields::Span,
    model::{Error, Field, Inventory, Result},
    package::{self, OFFICE, Parts, REL_NS, TYPES, escape},
    syntax::Syntax,
};
use reference_word::{field::Citation, xml};
use roxmltree::Node;
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
};

const NS: &str = "urn:scrinium-bib:word:1";
const DS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/customXml";
const B: &str = "http://schemas.openxmlformats.org/officeDocument/2006/bibliography";
const LEGACY: &str = "http://schemas.microsoft.com/office/word/2004/10/bibliography";
const XML: &str = "application/vnd.openxmlformats-officedocument.customXmlProperties+xml";
const BAD: Error = Error::Invalid;

#[derive(Default)]
pub(super) struct Store {
    native: Option<(String, Vec<Range<usize>>)>,
    snapshot: Option<Snapshot>,
}

struct Snapshot {
    part: String,
    props: String,
    rels: String,
    syntax: Option<Syntax>,
    locked: bool,
    fields: Vec<(String, String)>,
}

fn child(path: &str) -> Result<&str> {
    let name = path.strip_prefix("customXml/").ok_or(BAD)?;
    if !name.ends_with(".xml")
        || !name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.'))
    {
        return Err(BAD);
    }
    Ok(name)
}

fn rels(part: &str) -> Result<String> {
    Ok(format!("customXml/_rels/{}.rels", child(part)?))
}

fn target(s: &str) -> &str {
    s.strip_prefix("../")
        .or_else(|| s.strip_prefix('/'))
        .unwrap_or(s)
}

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn mark(field: &Field) -> Result<(String, String)> {
    let code = if field.tags.is_empty() {
        field.code.split_whitespace().collect::<Vec<_>>().join(" ")
    } else {
        Citation::parse(&field.code)
            .map_err(|_| Error::Unsupported)?
            .code()
    };
    Ok((digest(code.as_bytes()), digest(field.text.as_bytes())))
}

fn source(n: Node<'_, '_>, ns: &str, out: &mut String, depth: u32) -> Result<()> {
    if depth > 24 || n.tag_name().namespace() != Some(ns) || n.attributes().len() != 0 {
        return Err(Error::Unsupported);
    }
    let name = n.tag_name().name();
    out.push_str(&format!("<b:{name}"));
    if depth == 0 {
        out.push_str(&format!(" xmlns:b=\"{ns}\""));
    }
    out.push('>');
    for part in n.children() {
        if part.is_element() {
            source(part, ns, out, depth + 1)?;
        }
        if part.is_text() {
            out.push_str(&escape(part.text().unwrap_or_default()));
        }
    }
    out.push_str(&format!("</b:{name}>"));
    Ok(())
}

// Version 1 covered only a CSL payload. Version 2 binds the chosen notation
// to that payload, or to an empty payload for editable native fields.
fn state_digest(syntax: Option<&str>, payload: Option<&str>) -> String {
    let hash = digest(payload.unwrap_or_default().as_bytes());
    match syntax {
        Some(json) => digest(format!("{hash}:{json}").as_bytes()),
        None => hash,
    }
}

fn read_state(
    n: Node<'_, '_>,
    part: &str,
    parts: &Parts,
    info: &mut Inventory,
) -> Result<Snapshot> {
    if n.tag_name().name() != "state" {
        return Err(Error::Unsupported);
    }
    let version = n.attribute("version").ok_or(BAD)?;
    if !matches!(version, "1" | "2") {
        return Err(Error::Unsupported);
    }
    let mut notation = None;
    let mut fields = vec![];
    for item in n.children().filter(|n| n.is_element()) {
        if item.children().any(|n| n.is_element()) {
            return Err(BAD);
        }
        if item.has_tag_name((NS, "syntax")) && version == "2" && notation.is_none() {
            notation = Some(item.text().ok_or(BAD)?);
        } else if item.has_tag_name((NS, "payload")) && info.state.is_none() {
            info.state = Some(item.text().ok_or(BAD)?.to_owned());
        } else if item.has_tag_name((NS, "field")) {
            let key = item.attribute("code").ok_or(BAD)?;
            let result = item.attribute("result").ok_or(BAD)?;
            if [key, result]
                .iter()
                .any(|s| s.len() != 64 || !s.bytes().all(|b| b.is_ascii_hexdigit()))
            {
                return Err(BAD);
            }
            fields.push((key.into(), result.into()));
        } else {
            return Err(BAD);
        }
    }
    if (version == "2") != notation.is_some()
        || fields.is_empty()
        || (info.state.is_none() && notation.is_none())
    {
        return Err(BAD);
    }
    if n.attribute("digest") != Some(&state_digest(notation, info.state.as_deref())) {
        return Err(Error::Edited);
    }
    let syntax = notation
        .map(|s| serde_json::from_str::<Syntax>(s).map_err(|_| BAD))
        .transpose()?;
    if syntax.as_ref().is_some_and(|s| !s.valid()) {
        return Err(BAD);
    }
    let rels = rels(part)?;
    let doc = package::parse(package::text(parts, &rels)?)?;
    let mut relations = doc.root_element().children().filter(|n| n.is_element());
    let rel = relations.next().ok_or(BAD)?;
    if relations.next().is_some()
        || rel.attribute("Type") != Some(&format!("{OFFICE}customXmlProps"))
    {
        return Err(BAD);
    }
    let name = rel.attribute("Target").ok_or(BAD)?;
    let props = format!(
        "customXml/{}",
        name.strip_prefix("/customXml/").unwrap_or(name)
    );
    child(&props)?;
    let data = package::parse(package::text(parts, &props)?)?;
    if !data.root_element().has_tag_name((DS, "datastoreItem"))
        || !data
            .descendants()
            .any(|n| n.has_tag_name((DS, "schemaRef")) && n.attribute((DS, "uri")) == Some(NS))
    {
        return Err(BAD);
    }
    // Submission removes these two parts. A second owner would leave a
    // dangling relationship, so refuse to proceed on shared or aliased data.
    let types = package::parse(package::text(parts, TYPES)?)?;
    if !types.root_element().children().any(|n| {
        n.attribute("PartName") == Some(&format!("/{props}"))
            && n.attribute("ContentType") == Some(XML)
    }) {
        return Err(BAD);
    }
    for path in parts.keys().filter(|s| s.ends_with(".rels")) {
        let doc = package::parse(package::text(parts, path)?)?;
        for r in doc.root_element().children().filter(|n| n.is_element()) {
            if r.attribute("TargetMode") == Some("External") {
                continue;
            }
            let name = r
                .attribute("Target")
                .and_then(|s| s.rsplit('/').next())
                .ok_or(BAD)?;
            if (name.eq_ignore_ascii_case(child(&props)?) && path != &rels)
                || (name.eq_ignore_ascii_case(child(part)?)
                    && (path != RELS || r.attribute("Type") != Some(&format!("{OFFICE}customXml"))))
            {
                return Err(BAD);
            }
        }
    }
    Ok(Snapshot {
        part: part.into(),
        props,
        rels,
        syntax,
        locked: info.state.is_some(),
        fields,
    })
}

fn filter(parts: &mut Parts, path: &str, drop: impl Fn(Node<'_, '_>) -> bool) -> Result<()> {
    let data = package::text(parts, path)?;
    let xml = package::parse(data)?;
    let mut out = data.to_string();
    for node in xml
        .root_element()
        .children()
        .rev()
        .filter(|n| n.is_element() && drop(*n))
    {
        out.replace_range(node.range(), "");
    }
    package::replace(parts, path, out)
}

fn append(parts: &mut Parts, path: &str, element: &str) -> Result<()> {
    let data = package::text(parts, path)?;
    let xml = package::parse(data)?;
    let mut out = data.to_string();
    let root = xml.root_element().range();
    let element_xml = &data[root.clone()];
    if element_xml.ends_with("/>") {
        let name = element_xml[1..]
            .split([' ', '\n', '\r', '\t', '/'])
            .next()
            .ok_or(BAD)?;
        out.replace_range(root.end - 2..root.end, &format!(">{element}</{name}>"));
    } else {
        let insert = data[..root.end].rfind("</").ok_or(BAD)?;
        out.insert_str(insert, element);
    }
    package::replace(parts, path, out)
}

impl Store {
    pub(super) fn syntax(&self) -> Option<&Syntax> {
        self.snapshot.as_ref()?.syntax.as_ref()
    }

    pub(super) fn read(parts: &Parts, info: &mut Inventory) -> Result<Self> {
        let mut store = Self::default();
        let mut links = HashSet::new();
        if parts.contains_key(RELS) {
            let doc = package::parse(package::text(parts, RELS)?)?;
            for rel in doc
                .root_element()
                .children()
                .filter(|r| r.attribute("Type") == Some(&format!("{OFFICE}customXml")))
            {
                let path = target(rel.attribute("Target").ok_or(BAD)?);
                if !parts.contains_key(path) || !links.insert(path.to_owned()) {
                    return Err(BAD);
                }
            }
        }
        for path in parts
            .keys()
            .filter(|p| p.starts_with("customXml/") && p.ends_with(".xml"))
        {
            let doc = package::parse(package::text(parts, path)?)?;
            let root = doc.root_element();
            match root.tag_name().namespace() {
                Some(ns @ (B | LEGACY)) => {
                    if store.native.is_some()
                        || root.tag_name().name() != "Sources"
                        || !links.contains(path)
                    {
                        return Err(BAD);
                    }
                    let mut owned = vec![];
                    for n in root.children().filter(|n| n.is_element()) {
                        if !n.has_tag_name((ns, "Source")) {
                            return Err(BAD);
                        }
                        let mut body = String::new();
                        source(n, ns, &mut body, 0)?;
                        if xml::parse_source(&body).is_ok_and(|s| s.managed.is_some()) {
                            owned.push(n.range());
                        }
                        info.sources.push(body);
                    }
                    store.native = Some((path.to_owned(), owned));
                }
                Some(NS) => {
                    if store.snapshot.is_some() || !links.contains(path) {
                        return Err(BAD);
                    }
                    store.snapshot = Some(read_state(root, path, parts, info)?);
                }
                _ => {}
            }
        }
        Ok(store)
    }

    // Some Word producers, including python-docx, include an empty b:Sources
    // store even in a brand-new manuscript. Reuse it and preserve its settings.
    pub(super) fn insert_sources(&self, parts: &mut Parts, sources: &str) -> Result<()> {
        if let Some((path, _)) = &self.native {
            let doc = package::parse(package::text(parts, path)?)?;
            let root = doc.root_element();
            if !root.has_tag_name((B, "Sources")) || root.first_element_child().is_some() {
                return Err(Error::Foreign);
            }
            return append(parts, path, sources);
        }
        if !parts.contains_key(RELS) {
            package::replace(parts, RELS, format!(r#"<Relationships xmlns="{REL_NS}"/>"#))?;
        }
        let part = add_store(parts, &digest(sources.as_bytes()), B)?;
        package::replace(
            parts,
            &part,
            format!(r#"<b:Sources xmlns:b="{B}">{sources}</b:Sources>"#),
        )
    }

    // An unmodified generated result can look like a marker, e.g. "(1)".
    // Never exempt an edited native result or any text outside these fields.
    pub(super) fn saved_results(
        &self,
        info: &Inventory,
        spans: &[Span],
    ) -> Result<Vec<Range<usize>>> {
        let Some(snapshot) = &self.snapshot else {
            return Ok(Vec::new());
        };
        let saved = snapshot.fields.iter().collect::<HashSet<_>>();
        let mut results = Vec::new();
        for span in spans {
            let field = match span.citation {
                Some(i) => info.citations.get(i),
                None => info.bibliography.as_ref(),
            }
            .ok_or(BAD)?;
            if saved.contains(&mark(field)?) {
                results.push(span.result.clone());
            }
        }
        Ok(results)
    }

    pub(super) fn verify(&self, info: &Inventory) -> Result<()> {
        let mut remaining = HashMap::<_, usize>::new();
        if let Some(snapshot) = self.snapshot.as_ref().filter(|s| s.locked) {
            for pair in &snapshot.fields {
                *remaining.entry(pair).or_default() += 1;
            }
        }
        let mut unlocked = HashSet::new();
        for field in info.citations.iter().chain(&info.bibliography) {
            let pair = mark(field)?;
            if field.locked {
                let count = remaining.get_mut(&pair).ok_or(Error::Edited)?;
                *count = count.checked_sub(1).ok_or(Error::Edited)?;
            } else {
                unlocked.insert(pair.0);
            }
        }
        if remaining
            .iter()
            .any(|((key, _), count)| *count > 0 && unlocked.contains(key))
        {
            return Err(Error::Edited);
        }
        Ok(())
    }

    pub(super) fn update(
        &self,
        parts: &mut Parts,
        syntax: &Syntax,
        info: &Inventory,
        payload: Option<&str>,
    ) -> Result<()> {
        if payload.is_some_and(|p| p.trim().is_empty()) {
            return Err(BAD);
        }
        let json = serde_json::to_string(syntax).map_err(|_| BAD)?;
        let hash = state_digest(Some(&json), payload);
        let mut xml = format!(
            r#"<state xmlns="{NS}" version="2" digest="{hash}"><syntax>{}</syntax>"#,
            escape(&json)
        );
        if let Some(payload) = payload {
            xml.push_str(&format!("<payload>{}</payload>", escape(payload)));
        }
        for field in info.citations.iter().chain(&info.bibliography) {
            if field.locked != payload.is_some() {
                return Err(BAD);
            }
            let (code, result) = mark(field)?;
            xml.push_str(&format!(r#"<field code="{code}" result="{result}"/>"#));
        }
        xml.push_str("</state>");
        let part = if let Some(previous) = &self.snapshot {
            previous.part.clone()
        } else {
            add_store(parts, &hash, NS)?
        };
        package::replace(parts, &part, xml)?;
        let mut reloaded = Inventory::default();
        let written = Self::read(parts, &mut reloaded)?;
        if reloaded.state.as_deref() != payload || written.syntax() != Some(syntax) {
            return Err(BAD);
        }
        written.verify(info)
    }

    pub(super) fn remove(&self, parts: &mut Parts) -> Result<()> {
        if let Some((path, ranges)) = &self.native {
            let mut xml = package::text(parts, path)?.to_owned();
            for range in ranges.iter().rev() {
                xml.replace_range(range.clone(), "");
            }
            package::replace(parts, path, xml)?;
        }
        if let Some(snapshot) = &self.snapshot {
            for name in [&snapshot.part, &snapshot.props, &snapshot.rels] {
                parts.remove(name).ok_or(BAD)?;
            }
            filter(parts, RELS, |n| {
                n.attribute("Target")
                    .is_some_and(|s| target(s) == snapshot.part)
            })?;
            filter(parts, TYPES, |n| {
                n.attribute("PartName").is_some_and(|s| {
                    [&snapshot.part, &snapshot.props]
                        .iter()
                        .any(|name| target(s) == **name)
                })
            })?;
        }
        Ok(())
    }
}

fn add_store(parts: &mut Parts, hash: &str, namespace: &str) -> Result<String> {
    let doc = package::parse(package::text(parts, RELS)?)?;
    let ids = doc
        .root_element()
        .children()
        .filter_map(|n| n.attribute("Id"))
        .collect::<HashSet<_>>();
    let names = parts
        .keys()
        .map(|s| s.to_ascii_lowercase())
        .collect::<HashSet<_>>();
    for i in 1..=4096 {
        let part = format!("customXml/item{i}.xml");
        let props = format!("customXml/itemProps{i}.xml");
        let rels = rels(&part)?;
        let id = format!("rScrinium{i}");
        if ids.contains(id.as_str())
            || [&part, &props, &rels]
                .iter()
                .any(|name| names.contains(&name.to_ascii_lowercase()))
        {
            continue;
        }
        let guid = format!(
            "{{{}-{}-{}-{}-{}}}",
            &hash[..8],
            &hash[8..12],
            &hash[12..16],
            &hash[16..20],
            &hash[20..32]
        )
        .to_ascii_uppercase();
        let data = format!(
            r#"<ds:datastoreItem xmlns:ds="{DS}" ds:itemID="{guid}"><ds:schemaRefs><ds:schemaRef ds:uri="{namespace}"/></ds:schemaRefs></ds:datastoreItem>"#
        );
        package::replace(parts, &props, data)?;
        package::replace(
            parts,
            &rels,
            format!(
                r#"<Relationships xmlns="{REL_NS}"><Relationship Id="rId1" Type="{OFFICE}customXmlProps" Target="itemProps{i}.xml"/></Relationships>"#
            ),
        )?;
        append(
            parts,
            RELS,
            &format!(
                r#"<Relationship xmlns="{REL_NS}" Id="{id}" Type="{OFFICE}customXml" Target="../{part}"/>"#
            ),
        )?;
        append(
            parts,
            TYPES,
            &format!(r#"<Override xmlns="{CONTENT}" PartName="/{props}" ContentType="{XML}"/>"#),
        )?;
        return Ok(part);
    }
    Err(Error::TooLarge)
}
