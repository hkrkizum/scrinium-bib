//! Convert approved ranges to in-memory field codes and native Word sources.
//! Never reinterpret a project alias as a Word instruction or as XML.
use super::{BAD, Cut, Draft, Error, Result, Site, W, kind};
use crate::{
    Document, Field,
    fields::escape,
    package::{self, DOC},
};
use reference_word::{
    field::Citation,
    protocol::{Options, Work},
};
use roxmltree::Node;
use std::collections::{HashMap, HashSet};

impl Draft {
    /// Resolve every key against one project's public records. The resulting
    /// document keeps the original file digest for conflict detection. Its
    /// initial field displays show the markers for side-by-side review.
    pub fn bind(self, works: &HashMap<String, Work>) -> Result<Document> {
        self.bind_with_aliases(works, &HashMap::new())
    }

    /// Resolve explicitly approved project aliases to canonical project keys.
    /// Never infer equivalence by DOI, title or row number. Aliases cannot
    /// shadow another work, chain through other aliases or switch libraries.
    pub fn bind_with_aliases(
        self,
        works: &HashMap<String, Work>,
        aliases: &HashMap<String, String>,
    ) -> Result<Document> {
        if self.scan.issues != 0 {
            return Err(BAD);
        }
        let sites = &self.scan.sites;
        if sites.is_empty() {
            return Err(Error::Unresolved);
        }
        let mut tags = HashMap::<&str, String>::new();
        let mut sources = Vec::new();
        let mut source_bytes = 0;
        let mut used = HashSet::new();
        let mut library = None;
        for key in sites.iter().flat_map(|s| &s.keys) {
            if tags.contains_key(key.as_str()) {
                continue;
            }
            let canonical = aliases.get(key).unwrap_or(key);
            let work = works.get(canonical).ok_or(Error::Unresolved)?;
            if aliases.contains_key(canonical)
                || works.get(key).is_some_and(|existing| existing != work)
            {
                return Err(Error::Unresolved);
            }
            if let Some(tag) = tags.get(canonical.as_str()) {
                tags.insert(key, tag.clone());
                continue;
            }
            let record = work.record();
            if !used.insert(record.reference_id)
                || library.as_ref().is_some_and(|id| id != &record.library_id)
            {
                return Err(Error::Unresolved);
            }
            library = Some(record.library_id);
            let tag = format!("SCR{}", record.reference_id.0);
            let xml = work.source_xml(&tag, None).map_err(|_| Error::Unresolved)?;
            source_bytes += xml.len();
            sources.push(xml);
            if source_bytes > package::MAX_XML {
                return Err(Error::TooLarge);
            }
            if canonical != key {
                tags.insert(canonical, tag.clone());
            }
            tags.insert(key.as_str(), tag);
        }
        let mut doc = self.document;
        // Word has only a page switch. Keep chapter and section locators
        // out of it and use the same static-only route as multi-item pages.
        let mut locators = self.scan.group_pages;
        for (index, site) in sites.iter().enumerate() {
            if let Some(value) = site.page.as_ref().filter(|value| non_page(value)) {
                locators.insert(index, vec![value.clone()]);
            }
        }
        if doc.is_odt() {
            // The same verified CSL input as DOCX, never written to an ODT.
            doc.inventory.sources = sources;
            doc.inventory.group_pages = locators;
            for site in sites {
                let cite = citation(site, &tags)?;
                doc.inventory.citations.push(Field {
                    code: cite.code(),
                    tags: cite.tags,
                    text: site.text.clone(),
                    locked: false,
                });
            }
            doc.odt_cuts = Some(self.scan.cuts);
            doc.verify()?;
            return Ok(doc);
        }
        let original = doc.parts.clone();
        let old = package::text(&doc.parts, DOC)?;
        let mut out = String::with_capacity(old.len());
        let mut offset = 0;
        let mut pending = self.scan.cuts.as_slice();
        let parsed = package::parse(old)?;
        for node in parsed.descendants().filter(|&n| kind(n) == "t") {
            let range = node.range();
            let count = pending.partition_point(|cut| cut.element == range.start);
            if count == 0 {
                continue;
            }
            let (cuts, next) = pending.split_at(count);
            pending = next;
            out.push_str(old.get(offset..range.start).ok_or(BAD)?);
            rewrite_text(old, node, cuts, &mut out, |out, index| {
                field(out, sites.get(index).ok_or(BAD)?, &tags)
            })?;
            offset = range.end;
        }
        if !pending.is_empty() {
            return Err(BAD);
        }
        out.push_str(&old[offset..]);
        package::replace(&mut doc.parts, DOC, out)?;
        doc.state
            .insert_sources(&mut doc.parts, &sources.concat())?;
        let mut result = Document::from_parts(doc.path, doc.parts, doc.digest, doc.syntax)?;
        result.draft_parts = Some(super::Original {
            parts: original,
            concealed: self.scan.concealed,
        });
        result.inventory.group_pages = locators;
        result.verify()?;
        if result.inventory.citations.len() != sites.len() {
            return Err(BAD);
        }
        Ok(result)
    }
}

fn non_page(value: &str) -> bool {
    value.starts_with("chap. ") || value.starts_with("sec. ")
}

fn citation(site: &Site, tags: &HashMap<&str, String>) -> Result<Citation> {
    // Several spellings inside one group can now refer to a single work.
    // Keep its first position and never coalesce distinct sites.
    let mut unique = Vec::new();
    for key in &site.keys {
        let tag = tags.get(key.as_str()).ok_or(Error::Unresolved)?;
        if !unique.contains(tag) {
            unique.push(tag.clone());
        }
    }
    let options = Options {
        page: site
            .page
            .clone()
            .filter(|v| !non_page(v))
            .unwrap_or_default(),
        ..site.modifiers.clone()
    };
    Citation::new(unique, options).map_err(|_| BAD)
}

fn field(out: &mut String, site: &Site, tags: &HashMap<&str, String>) -> Result<()> {
    let code = citation(site, tags)?.code();
    out.push_str(&format!(r#"<w:r xmlns:w="{W}"><w:fldChar w:fldCharType="begin"/></w:r><w:r xmlns:w="{W}"><w:instrText xml:space="preserve">{}</w:instrText></w:r><w:r xmlns:w="{W}"><w:fldChar w:fldCharType="separate"/></w:r><w:r xmlns:w="{W}"><w:t>{}</w:t></w:r><w:r xmlns:w="{W}"><w:fldChar w:fldCharType="end"/></w:r>"#,escape(&code),escape(&site.text)));
    Ok(())
}

fn literal(out: &mut String, value: &str) {
    if !value.is_empty() {
        out.push_str(&format!(
            r#"<w:t xmlns:w="{W}" xml:space="preserve">{}</w:t>"#,
            escape(value)
        ));
    }
}

// Close and resume the surrounding run at each insertion, duplicating only
// its opening tag and direct formatting. Other children stay byte-for-byte
// where they were, including drawings and breaks outside the selected text.
fn rewrite_text(
    old: &str,
    node: Node<'_, '_>,
    cuts: &[Cut],
    out: &mut String,
    insert: impl Fn(&mut String, usize) -> Result<()>,
) -> Result<()> {
    let run = node.parent_element().ok_or(BAD)?;
    let name = old[run.range()]
        .get(1..)
        .and_then(|s| s.split([' ', '\n', '\r', '\t', '>']).next())
        .ok_or(BAD)?;
    let open = &old[run.range().start..run.first_child().ok_or(BAD)?.range().start];
    let props = run
        .first_element_child()
        .filter(|&n| kind(n) == "rPr")
        .map(|n| &old[n.range()])
        .unwrap_or_default();
    let value = node.children().filter_map(|n| n.text()).collect::<String>();
    let mut offset = 0;
    for cut in cuts {
        literal(out, value.get(offset..cut.local.start).ok_or(BAD)?);
        if let Some(index) = cut.insert {
            out.push_str(&format!("</{name}>"));
            insert(out, index)?;
            out.push_str(open);
            out.push_str(props);
        }
        offset = cut.local.end;
        if out.len() > package::MAX_XML {
            return Err(Error::TooLarge);
        }
    }
    literal(out, value.get(offset..).ok_or(BAD)?);
    Ok(())
}
