//! Recover destinations from rendered links, never from the requested source keys.
use crate::documents::{Document, Result, W};
pub(super) type Titles = BTreeMap<String, String>;
use quick_xml::{Reader, escape::resolve_predefined_entity, events::Event};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Observed {
    groups: Vec<Vec<String>>,
    entries: Vec<(String, String)>,
    pub(super) text: String,
}

fn spaces(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Observed {
    pub(super) fn verify(&self, expected: &[Vec<&str>], titles: &Titles) -> Result {
        if self.groups != expected {
            return Err(format!(
                "Citation groups: expected {expected:?}, got {:?}",
                self.groups
            )
            .into());
        }
        let entries = self
            .entries
            .iter()
            .map(|(k, t)| (k, spaces(t)))
            .collect::<BTreeMap<_, _>>();
        if entries.len() != self.entries.len() || entries.keys().copied().ne(titles.keys()) {
            return Err(format!(
                "Missing or duplicate bibliography entries: {:?}",
                self.entries
            )
            .into());
        }
        let bibliography = entries
            .values()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join("\n");
        for (key, title) in titles {
            if !entries[key].contains(title) || bibliography.matches(title).count() != 1 {
                return Err(format!("Incorrect bibliography for {key}: {bibliography}").into());
            }
        }
        Ok(())
    }
}

pub(super) fn parse_html(raw: &str) -> Result<Observed> {
    let mut page = Observed::default();
    let mut reader = Reader::from_str(raw);
    // The renderer emits HTML void elements, not paired XML elements.
    reader.config_mut().check_end_names = false;
    reader.config_mut().allow_unmatched_ends = true;
    let mut depth = 0;
    let mut entry = None;
    loop {
        match reader.read_event()? {
            Event::Start(tag) if matches!(tag.name().as_ref(), b"script" | b"style") => {
                // Raw script and CSS can contain unescaped less-than signs.
                let end = if tag.name().as_ref() == b"script" {
                    b"</script>".as_slice()
                } else {
                    b"</style>".as_slice()
                };
                let offset = reader
                    .get_ref()
                    .windows(end.len())
                    .position(|s| s.eq_ignore_ascii_case(end))
                    .ok_or("Unterminated raw HTML element")?;
                std::io::BufRead::consume(&mut reader.stream(), offset);
            }
            Event::Start(tag) => {
                let attrs = tag
                    .html_attributes()
                    .map(|attr| -> Result<_> {
                        let attr = attr?;
                        Ok((
                            String::from_utf8(attr.key.as_ref().to_vec())?,
                            String::from_utf8(attr.value.to_vec())?,
                        ))
                    })
                    .collect::<Result<BTreeMap<_, _>>>()?;
                if attrs.contains_key("data-cites") {
                    page.groups.push(vec![])
                }
                if attrs
                    .get("role")
                    .is_some_and(|role| role == "doc-biblioref")
                {
                    let key = attrs
                        .get("href")
                        .and_then(|v| v.strip_prefix("#ref-"))
                        .ok_or("Invalid HTML citation target")?;
                    page.groups
                        .last_mut()
                        .ok_or("Ungrouped citation")?
                        .push(key.to_owned());
                }
                if tag.name().as_ref() == b"div" {
                    depth += 1
                }
                if attrs
                    .get("class")
                    .is_some_and(|s| s.split_whitespace().any(|c| c == "csl-entry"))
                {
                    let key = attrs
                        .get("id")
                        .and_then(|v| v.strip_prefix("ref-"))
                        .ok_or("Missing reference ID")?;
                    page.entries.push((key.to_owned(), String::new()));
                    entry = Some(depth);
                }
            }
            Event::End(tag) if tag.name().as_ref() == b"div" => {
                if entry == Some(depth) {
                    entry = None
                }
                depth -= 1;
            }
            Event::Text(text) => {
                let data = text.decode()?;
                page.text.push_str(&data);
                if let Some((_, value)) = page.entries.last_mut().filter(|_| entry.is_some()) {
                    value.push_str(&data)
                }
            }
            Event::GeneralRef(entity) => {
                let data = if let Some(c) = entity.resolve_char_ref()? {
                    c.to_string()
                } else {
                    let name = entity.decode()?;
                    match name.as_ref() {
                        "nbsp" => " ".into(),
                        other => resolve_predefined_entity(other)
                            .unwrap_or_default()
                            .to_owned(),
                    }
                };
                page.text.push_str(&data);
                if let Some((_, value)) = page.entries.last_mut().filter(|_| entry.is_some()) {
                    value.push_str(&data)
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if page.text.contains("@study2024") || page.text.contains("@group2025") {
        return Err("Unresolved HTML citation".into());
    }
    Ok(page)
}

pub(super) fn parse_docx(xml: &str, titles: &Titles) -> Result<Observed> {
    let doc = Document::parse(xml)?;
    let mut page = Observed::default();
    let mut links = vec![];
    let mut bookmark = None;
    let mut aliases = BTreeMap::new();
    for n in doc
        .descendants()
        .filter(|n| n.tag_name().namespace() == Some(W))
    {
        match n.tag_name().name() {
            "hyperlink" => {
                let anchor = n
                    .attribute((W, "anchor"))
                    .ok_or("Missing hyperlink target")?;
                links.push(anchor.trim_start_matches("ref-").to_owned());
            }
            "t" => {
                let text = n.text().unwrap_or_default();
                page.text.push_str(text);
                if text.contains('@') {
                    return Err("Unresolved DOCX citation".into());
                }
                if text.contains('\u{3002}') && !links.is_empty() {
                    page.groups.push(std::mem::take(&mut links))
                }
            }
            "bookmarkStart" => bookmark = n.attribute((W, "name")),
            "p" if n
                .children()
                .filter(|p| p.has_tag_name((W, "pPr")))
                .flat_map(|p| p.children())
                .any(|s| {
                    s.has_tag_name((W, "pStyle")) && s.attribute((W, "val")) == Some("Bibliography")
                }) =>
            {
                let text = n
                    .descendants()
                    .filter(|s| s.has_tag_name((W, "t")))
                    .filter_map(|s| s.text())
                    .collect::<String>();
                let target = bookmark.take().ok_or("Missing bibliography bookmark")?;
                let key = if target.starts_with('_') {
                    // Recent Pandoc versions use opaque bookmark names.
                    let normalized = spaces(&text);
                    let (id, _) = super::one(
                        titles
                            .iter()
                            .filter(|(_, t)| normalized.contains(t.as_str())),
                        "bookmark title",
                    )?;
                    if aliases.insert(target, id).is_some() {
                        return Err("Ambiguous bookmark".into());
                    }
                    id.to_owned()
                } else {
                    target.trim_start_matches("ref-").to_owned()
                };
                page.entries.push((key, text));
            }
            _ => {}
        }
    }
    if !links.is_empty() {
        return Err("Unexpected trailing citation".into());
    }
    for key in page.groups.iter_mut().flatten() {
        if let Some(id) = aliases.get(key.as_str()) {
            key.clone_from(*id)
        }
    }
    Ok(page)
}
