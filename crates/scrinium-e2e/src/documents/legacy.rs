//! Inspect the original Word trial by following its source-list relationship.
use super::{BTreeMap, Document, MAIN, MIB, Package, REL, Result, W, one};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use unicode_normalization::UnicodeNormalization;

const BIB: &str = "http://schemas.openxmlformats.org/officeDocument/2006/bibliography";
type Sources = BTreeMap<String, String>;

fn normalize(text: &str) -> String {
    text.nfkc()
        .flat_map(char::to_lowercase)
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn check_state(
    tags: &[String],
    sources: &Sources,
    lists: &[String],
    expected: &str,
    with_list: bool,
) -> Result<Value> {
    if !"ABA".starts_with(expected) || (with_list && expected != "ABA") {
        return Err("Unknown trial checkpoint".into());
    }
    let names = [
        "aster: a fictional study of blue bookmarks",
        "birch: a fictional survey of paper maps",
    ];
    let entries = lists.iter().map(|s| normalize(s)).collect::<Vec<_>>();
    let [aster, birch] = names.map(|title| {
        entries
            .iter()
            .map(|text| text.matches(title).count())
            .sum::<usize>()
    });
    let distinct = tags.iter().collect::<BTreeSet<_>>();
    let mut issues = vec![];
    if tags.len() != expected.len()
        || distinct.len() != expected.len().min(2)
        || (expected == "ABA" && tags.first() != tags.last())
    {
        issues.push("citation_pattern");
    }
    let mapped = tags
        .iter()
        .map(|key| sources.get(key).map(|s| normalize(s)));
    if !mapped.eq(expected
        .bytes()
        .map(|c| Some(names[usize::from(c == b'B')].to_owned())))
    {
        issues.push("citation_source_mapping");
    }
    if sources.keys().ne(distinct.iter().copied()) {
        issues.push("document_source_set")
    }
    if lists.len() != usize::from(with_list) {
        issues.push("bibliography_count")
    }
    if [aster, birch] != [usize::from(with_list); 2] {
        issues.push("bibliography_titles")
    }
    Ok(json!({
        "status": if issues.is_empty() {"PASS"} else {"FAIL"},
        "tags":tags,"citations":tags.len(),"distinct_cited":distinct.len(),
        "sources":sources.len(),"uncited":sources.keys().filter(|k|!distinct.contains(k)).count(),
        "bibliographies":lists.len(),"rendered":{"Aster":aster,"Birch":birch},"issues":issues
    }))
}

fn citation_tag(text: &str) -> Result<Option<&str>> {
    let mut tokens = text.split_ascii_whitespace();
    let tag = match tokens.next() {
        Some(k) if k.eq_ignore_ascii_case("citation") => {
            let token = tokens.next().ok_or("Missing citation tag")?;
            let key = token
                .strip_prefix('"')
                .and_then(|t| t.strip_suffix('"'))
                .unwrap_or(token);
            if key.is_empty() || !key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                return Err("Invalid citation tag".into());
            }
            Some(key)
        }
        Some(k) if k.eq_ignore_ascii_case("bibliography") => None,
        _ => return Err("Unknown field code".into()),
    };
    while let Some(switch) = tokens.next() {
        let value = tokens.next().ok_or("Missing switch value")?;
        match switch {
            r"\l" | r"\L" if value.bytes().all(|b| b.is_ascii_digit()) => {}
            r"\*" if value.eq_ignore_ascii_case("MERGEFORMAT") => {}
            _ => return Err("Unsupported field switch".into()),
        }
    }
    Ok(tag)
}

fn sources(archive: &mut Package<'_>) -> Result<Sources> {
    let xml = archive.xml("word/_rels/document.xml.rels", 4 * MIB)?;
    let rels = Document::parse(&xml)?;
    let kind = format!("{REL}customXml");
    let mut lists = Vec::new();
    for rel in rels
        .root_element()
        .children()
        .filter(|r| r.attribute("Type") == Some(&kind))
    {
        let target = rel
            .attribute("Target")
            .ok_or("Missing relationship target")?;
        let part = target
            .strip_prefix("../")
            .or_else(|| target.strip_prefix('/'))
            .ok_or("Invalid relationship target")?;
        let number = part
            .strip_prefix("customXml/item")
            .and_then(|s| s.strip_suffix(".xml"))
            .ok_or("Invalid source part")?;
        if number.is_empty()
            || !number.bytes().all(|c| c.is_ascii_digit())
            || rel.attribute("TargetMode").is_some_and(|v| v != "Internal")
        {
            return Err("Source list must be internal".into());
        }
        let xml = archive.xml(part, 4 * MIB)?;
        let document = Document::parse(&xml)?;
        let root = document.root_element();
        if !root.has_tag_name((BIB, "Sources")) {
            continue;
        }
        let mut seen = BTreeSet::new();
        let mut list = Sources::new();
        for source in root.children().filter(|x| x.is_element()) {
            if !source.has_tag_name((BIB, "Source")) {
                return Err("Invalid source".into());
            }
            let field = |name| -> Result<String> {
                let node = one(
                    source.children().filter(|n| n.has_tag_name((BIB, name))),
                    name,
                )?;
                Ok(node.text().unwrap_or_default().to_owned())
            };
            let tag = field("Tag")?;
            if tag.is_empty() || !seen.insert(normalize(&tag)) {
                return Err("Empty or duplicate source tag".into());
            }
            list.insert(tag, field("Title")?);
        }
        lists.push(list);
    }
    one(lists, "Word source list")
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    Outside,
    Code,
    Display,
}

pub(super) fn inspect(bytes: &[u8]) -> Result<Value> {
    let mut archive = Package::open(bytes)?;
    let list = sources(&mut archive)?;
    let xml = archive.xml(MAIN, 4 * MIB)?;
    let doc = Document::parse(&xml)?;
    let root = doc.root_element();
    if !root.has_tag_name((W, "document")) {
        return Err("Missing Word document".into());
    }
    let body = one(
        root.children().filter(|n| n.has_tag_name((W, "body"))),
        "document body",
    )?;
    let mut state = State::Outside;
    let (mut code, mut text) = (String::new(), String::new());
    let (mut tags, mut entries) = (vec![], vec![]);
    for n in body
        .descendants()
        .filter(|n| n.tag_name().namespace() == Some(W))
    {
        match n.tag_name().name() {
            "fldSimple" | "del" | "ins" | "moveFrom" | "moveTo" | "delInstrText"
            | "txbxContent" => return Err("Unsupported field markup".into()),
            "fldChar" => {
                if !matches!(
                    n.attribute((W, "fldLock")),
                    None | Some("0" | "off" | "false")
                ) {
                    return Err("Locked trial field".into());
                }
                state = match (state, n.attribute((W, "fldCharType"))) {
                    (State::Outside, Some("begin")) => {
                        code.clear();
                        text.clear();
                        State::Code
                    }
                    (State::Code, Some("separate")) => State::Display,
                    (State::Display, Some("end")) => {
                        match citation_tag(&code)? {
                            None => entries.push(std::mem::take(&mut text)),
                            Some(_) if text.trim().is_empty() => {
                                return Err("Missing citation result".into());
                            }
                            Some(tag) => tags.push(tag.to_owned()),
                        }
                        State::Outside
                    }
                    _ => return Err("Malformed or nested field".into()),
                }
            }
            "instrText" if state == State::Code => code.push_str(n.text().unwrap_or_default()),
            "instrText" => return Err("Unexpected field instruction".into()),
            "t" if state == State::Display => text.push_str(n.text().unwrap_or_default()),
            "p" | "br" | "cr" | "tab" if state == State::Display => text.push(' '),
            _ => {}
        }
    }
    if state != State::Outside {
        return Err("Incomplete field".into());
    }
    check_state(&tags, &list, &entries, "ABA", true)
}

#[cfg(test)]
#[path = "legacy_tests.rs"]
mod tests;
