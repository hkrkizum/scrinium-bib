//! Local Word source XML and the history of approved immutable revisions.
//! The marker is a binding, not an authorization to modify a document.

use crate::{Blocked, Record, Source, protocol::Work};
use reference_domain::ReferenceId;
use roxmltree::{Document, Node};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};

const NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/bibliography";
// Word's Automation documentation also returns this pre-OOXML namespace.
// New sources always use the current OOXML namespace.
const LEGACY_NS: &str = "http://schemas.microsoft.com/office/word/2004/10/bibliography";
const PREFIX: &str = "Scrinium:1";
const BAD: Blocked = Blocked::AmbiguousSource;

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8] = b"0123456789abcdef";
    bytes
        .iter()
        .flat_map(|b| {
            [
                DIGITS[usize::from(b >> 4)] as char,
                DIGITS[usize::from(b & 15)] as char,
            ]
        })
        .collect()
}

fn names(people: &[(String, String)], group: Option<&str>) -> String {
    if let Some(name) = group {
        return format!("Corporate={name:?}");
    }
    people
        .iter()
        .map(|(surname, given)| format!("Last={surname:?} First={given:?}"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn tag_ok(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

fn element(name: &str, value: &str) -> String {
    let value = value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!("<b:{name}>{value}</b:{name}>")
}

impl Work {
    /// Identity and content version, independent of XML whitespace or Word's order.
    pub fn record(&self) -> Record {
        let mut hash = Sha256::new();
        let mut item = |s: &str| {
            hash.update((s.len() as u64).to_le_bytes());
            hash.update(s.as_bytes());
        };
        for (key, value) in &self.fields {
            item(key);
            item(value);
        }
        item("");
        for (family, given) in &self.authors {
            item(family);
            item(given);
        }
        if let Some(org) = &self.corporate {
            item(org);
        }
        Record {
            library_id: self.library.clone(),
            reference_id: ReferenceId(self.id),
            fingerprint: hex(&hash.finalize()),
        }
    }

    /// Public metadata in a single b:Source. Word owns GUID and display order.
    pub fn source_xml(&self, tag: &str, previous: Option<&str>) -> Result<String, Blocked> {
        self.validate().map_err(|_| BAD)?;
        if !tag_ok(tag) || previous.is_some_and(|s| !tag_ok(s) || tag.eq_ignore_ascii_case(s)) {
            return Err(BAD);
        }
        let marker = format!(
            "{PREFIX}:{}:{}:{}:{tag}:{}",
            self.library,
            self.id,
            self.record().fingerprint,
            previous.unwrap_or_default()
        );
        let mut out = format!("<b:Source xmlns:b=\"{NS}\">{}", element("Tag", tag));
        for (key, value) in &self.fields {
            out.push_str(&element(key, value));
        }
        if self.corporate.is_some() || !self.authors.is_empty() {
            out.push_str("<b:Author><b:Author>");
            if let Some(org) = &self.corporate {
                out.push_str(&element("Corporate", org));
            } else {
                out.push_str("<b:NameList>");
                for (family, given) in &self.authors {
                    out.push_str("<b:Person>");
                    out.push_str(&element("Last", family));
                    if !given.is_empty() {
                        out.push_str(&element("First", given));
                    }
                    out.push_str("</b:Person>");
                }
                out.push_str("</b:NameList>");
            }
            out.push_str("</b:Author></b:Author>");
        }
        out.push_str(&element("Comments", &marker));
        out.push_str("</b:Source>");
        if out.len() > 512 * 1024 {
            return Err(BAD);
        }
        Ok(out)
    }

    /// Public field differences to show before requesting approval in Word.
    pub fn differences(&self, old_xml: &str) -> Result<String, Blocked> {
        let (source, old, _) = read(old_xml)?;
        let old = old.ok_or(BAD)?;
        if self.library != old.library
            || self.id != old.id
            || source.fingerprint != old.record().fingerprint
        {
            return Err(Blocked::SourceChanged);
        }
        let mut before = old.fields;
        let mut after = self.fields.clone();
        before.insert(
            "Author".into(),
            names(&old.authors, old.corporate.as_deref()),
        );
        after.insert(
            "Author".into(),
            names(&self.authors, self.corporate.as_deref()),
        );
        let keys = before
            .keys()
            .chain(after.keys())
            .collect::<std::collections::BTreeSet<_>>();
        let diff = keys
            .into_iter()
            .filter(|k| before.get(*k) != after.get(*k))
            .map(|k| {
                format!(
                    "{k}: {} -> {}",
                    before.get(k).map_or("-", String::as_str),
                    after.get(k).map_or("-", String::as_str)
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        if diff.chars().count() > 1800 {
            return Err(Blocked::UnsupportedFields);
        }
        Ok(diff)
    }
}

fn child<'a, 'b>(node: Node<'a, 'b>, name: &str) -> Result<Option<Node<'a, 'b>>, Blocked> {
    let mut nodes = node
        .children()
        .filter(|n| n.is_element() && n.tag_name().name() == name);
    let first = nodes.next();
    if nodes.next().is_some() {
        return Err(BAD);
    }
    Ok(first)
}

fn value(node: Node<'_, '_>) -> Result<String, Blocked> {
    if node.children().any(|n| !n.is_text()) {
        return Err(BAD);
    }
    Ok(node.children().filter_map(|n| n.text()).collect())
}

// A Word contributor list may also contain editors, translators, etc.
// A corrected source cannot reproduce those roles. Allow empty placeholders
// but never silently discard any contributor during comparison or retargeting.
fn known_contributors(node: Node<'_, '_>, allowed: &[&str]) -> Result<(), Blocked> {
    for entry in node.children().filter(Node::is_element) {
        if !allowed.contains(&entry.tag_name().name())
            && entry
                .descendants()
                .any(|n| n.is_text() && n.text().is_some_and(|t| !t.trim().is_empty()))
        {
            return Err(BAD);
        }
    }
    Ok(())
}

fn authors(node: Node<'_, '_>, work: &mut Work) -> Result<(), Blocked> {
    known_contributors(node, &["Author"])?;
    let author = child(node, "Author")?.ok_or(BAD)?;
    known_contributors(author, &["Corporate", "NameList"])?;
    if let Some(org) = child(author, "Corporate")? {
        work.corporate = Some(value(org)?);
    }
    if let Some(names) = child(author, "NameList")? {
        for person in names.children().filter(|n| n.is_element()) {
            if person.tag_name().name() != "Person" {
                return Err(BAD);
            }
            known_contributors(person, &["First", "Last"])?;
            let last = value(child(person, "Last")?.ok_or(BAD)?)?;
            let first = child(person, "First")?
                .map(value)
                .transpose()?
                .unwrap_or_default();
            work.authors.push((last, first));
        }
    }
    Ok(())
}

fn read(xml: &str) -> Result<(Source, Option<Work>, Option<String>), Blocked> {
    if xml.len() > 512 * 1024 {
        return Err(BAD);
    }
    let doc = Document::parse_with_options(
        xml,
        roxmltree::ParsingOptions {
            nodes_limit: 20000,
            ..Default::default()
        },
    )
    .map_err(|_| BAD)?;
    let root = doc.root_element();
    let namespace = root.tag_name().namespace();
    if root.tag_name().name() != "Source"
        || !matches!(namespace, Some(NS | LEGACY_NS))
        || root
            .descendants()
            .filter(Node::is_element)
            .any(|n| n.tag_name().namespace() != namespace)
    {
        return Err(BAD);
    }
    let tag = value(child(root, "Tag")?.ok_or(BAD)?)?;
    let comment = child(root, "Comments")?
        .map(value)
        .transpose()?
        .unwrap_or_default();
    if !comment.starts_with("Scrinium:") {
        return Ok((
            Source {
                tag,
                managed: None,
                fingerprint: hex(&Sha256::digest(xml.as_bytes())),
            },
            None,
            None,
        ));
    }
    let pieces = comment.split(':').collect::<Vec<_>>();
    let ["Scrinium", "1", library, id, original, bound, previous] = pieces.as_slice() else {
        return Err(BAD);
    };
    if *bound != tag
        || !tag_ok(&tag)
        || original.len() != 64
        || !original.bytes().all(|b| b.is_ascii_hexdigit())
        || (!previous.is_empty() && !tag_ok(previous))
    {
        return Err(BAD);
    }
    let mut work = Work {
        library: (*library).to_owned(),
        id: id.parse().map_err(|_| BAD)?,
        authors: vec![],
        corporate: None,
        fields: BTreeMap::new(),
    };
    for node in root.children().filter(|n| n.is_element()) {
        match node.tag_name().name() {
            "Tag" | "Comments" | "Guid" | "LCID" | "RefOrder" => (),
            "Author" => {
                child(root, "Author")?;
                authors(node, &mut work)?;
            }
            key => {
                let text = value(node)?;
                if !text.is_empty() && work.fields.insert(key.into(), text).is_some() {
                    return Err(BAD);
                }
            }
        }
    }
    work.validate().map_err(|_| BAD)?;
    let mut record = work.record();
    let fingerprint = std::mem::replace(&mut record.fingerprint, (*original).into());
    let previous = (!previous.is_empty()).then(|| (*previous).to_owned());
    Ok((
        Source {
            tag,
            managed: Some(record),
            fingerprint,
        },
        Some(work),
        previous,
    ))
}

/// Parse an existing document source. Never claim a manual record by its tag.
pub fn parse_source(xml: &str) -> Result<Source, Blocked> {
    Ok(read(xml)?.0)
}

fn indentation(node: Node<'_, '_>) -> bool {
    node.is_text()
        && node
            .text()
            .is_some_and(|s| s.trim_matches([' ', '\t', '\r', '\n']).is_empty())
}

// Only recurse alongside the bounded tree emitted by Work::source_xml.
fn same_field(actual: Node<'_, '_>, expected: Node<'_, '_>) -> bool {
    if expected.is_text() {
        return actual.is_text() && actual.text() == expected.text();
    }
    if !actual.is_element()
        || actual.attributes().len() != 0
        || actual.tag_name().name() != expected.tag_name().name()
    {
        return false;
    }
    let mut children = actual.children().filter(|n| !indentation(*n));
    expected
        .children()
        .all(|field| children.next().is_some_and(|n| same_field(n, field)))
        && children.next().is_none()
}

/// Return only an initial, unchanged source whose entire content we can reproduce.
/// The caller must separately verify revision history, usage and user approval.
pub fn duplicate_candidate(raw: &str) -> Result<Option<Work>, Blocked> {
    let (source, Some(work), None) = read(raw)? else {
        return Ok(None);
    };
    if source.managed.as_ref() != Some(&work.record()) {
        return Ok(None);
    }
    // The usual metadata fingerprint ignores extra XML and Word-owned fields.
    // Allow only field ordering, indentation and one numeric display order.
    let xml = work.source_xml(&source.tag, None)?;
    let expected = Document::parse(&xml).map_err(|_| BAD)?;
    let actual = Document::parse(raw).map_err(|_| BAD)?;
    let root = actual.root_element();
    if actual.root().children().any(|n| !n.is_element()) || root.attributes().len() != 0 {
        return Ok(None);
    }
    let mut fields = BTreeMap::new();
    for field in root.children().filter(|n| !indentation(*n)) {
        if !field.is_element() || fields.insert(field.tag_name().name(), field).is_some() {
            return Ok(None);
        }
    }
    if let Some(order) = fields.remove("RefOrder") {
        let n = value(order)?;
        if order.attributes().len() != 0 || n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
            return Ok(None);
        }
    }
    for field in expected.root_element().children() {
        if !fields
            .remove(field.tag_name().name())
            .is_some_and(|n| same_field(n, field))
        {
            return Ok(None);
        }
    }
    Ok(fields.is_empty().then_some(work))
}

/// Resolve only linear revision chains. A partially relinked chain must stop edits.
pub fn resolve_history(
    sources: &mut [Source],
    xml: &[String],
    citations: &[(u32, String)],
) -> Result<(), Blocked> {
    if sources.len() != xml.len() {
        return Err(BAD);
    }
    let tags = sources
        .iter()
        .enumerate()
        .map(|(i, s)| (s.tag.as_str(), i))
        .collect::<HashMap<_, _>>();
    if tags.len() != sources.len() {
        return Err(BAD);
    }
    let cited = citations
        .iter()
        .map(|(_, s)| s.to_ascii_lowercase())
        .collect::<HashSet<_>>();
    let mut links = HashMap::new();
    for (i, s) in sources.iter().enumerate() {
        let Some(current) = &s.managed else {
            continue;
        };
        let Some(previous) = read(&xml[i])?.2 else {
            continue;
        };
        let &j = tags.get(previous.as_str()).ok_or(BAD)?;
        let prior = sources[j].managed.as_ref().ok_or(BAD)?;
        if prior.key() != current.key() || links.insert(j, i).is_some() {
            return Err(BAD);
        }
        if cited.contains(&previous.to_ascii_lowercase())
            || sources[j].fingerprint != prior.fingerprint
        {
            return Err(Blocked::SourceChanged);
        }
    }
    let mut visited = HashSet::new();
    for &start in links.keys() {
        let mut cursor = start;
        let mut chain = HashSet::new();
        while !visited.contains(&cursor) {
            if !chain.insert(cursor) {
                return Err(BAD);
            }
            let Some(&next) = links.get(&cursor) else {
                break;
            };
            cursor = next;
        }
        visited.extend(chain);
    }
    for &index in links.keys() {
        sources[index].managed = None;
    }
    Ok(())
}

/// Recover a public work only if the saved binding and actual source still agree.
pub fn work(xml: &str) -> Result<Work, Blocked> {
    let (source, work, _) = read(xml)?;
    let work = work.ok_or(Blocked::MissingSource)?;
    if source.managed.as_ref() != Some(&work.record()) {
        return Err(Blocked::SourceChanged);
    }
    Ok(work)
}
