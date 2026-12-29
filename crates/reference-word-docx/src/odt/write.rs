//! Apply approved UTF-8 cuts to their original XML fragments. Unrelated spans,
//! paragraphs, metadata, pictures and style sheets are not regenerated.
use super::{BAD, CONTENT, DIRECTORY, FO, MANIFEST, OFFICE, STYLE, TEXT, THUMBNAIL, body};
use crate::{
    Error, Rendered, Result, Run,
    draft::Cut,
    fields::escape,
    package::{self, Parts},
};
use roxmltree::Node;
use std::collections::{BTreeSet, HashSet};

fn bits(run: &Run) -> u8 {
    u8::from(run.bold)
        | u8::from(run.italic) << 1
        | u8::from(run.superscript) << 2
        | u8::from(run.subscript) << 3
}

fn bounded(out: &str) -> Result<()> {
    if out.len() > package::MAX_XML {
        return Err(Error::TooLarge);
    }
    Ok(())
}

fn style_name(parts: &Parts, tree: &roxmltree::Document<'_>) -> Result<String> {
    let mut names = HashSet::new();
    let mut collect = |doc: &roxmltree::Document<'_>| {
        names.extend(
            doc.descendants()
                .filter_map(|n| n.attribute((STYLE, "name")))
                .map(str::to_owned),
        );
    };
    collect(tree);
    if parts.contains_key("styles.xml") {
        collect(&package::parse(package::text(parts, "styles.xml")?)?);
    }
    for i in 0..=names.len() {
        let prefix = format!("SbCsl{i}_");
        if (1..12).all(|n| !names.contains(&format!("{prefix}{n}"))) {
            return Ok(prefix);
        }
    }
    Err(BAD)
}

fn line(out: &mut String, runs: &[Run], styles: &mut BTreeSet<u8>, prefix: &str) -> Result<()> {
    if !runs.iter().any(|r| !r.text.trim().is_empty()) {
        return Err(Error::Invalid);
    }
    for run in runs {
        if run.superscript && run.subscript {
            return Err(Error::Invalid);
        }
        bounded(&run.text)?;
        let style = bits(run);
        if style != 0 {
            styles.insert(style);
            out.push_str(&format!(
                r#"<text:span xmlns:text="{TEXT}" text:style-name="{prefix}{style}">"#
            ));
        }
        out.push_str(&escape(&run.text));
        if style != 0 {
            out.push_str("</text:span>");
        }
        bounded(out)?;
    }
    Ok(())
}

fn definitions(styles: &BTreeSet<u8>, prefix: &str) -> String {
    let mut out = String::new();
    for &bits in styles {
        out.push_str(&format!(r#"<style:style xmlns:style="{STYLE}" xmlns:fo="{FO}" style:name="{prefix}{bits}" style:family="text"><style:text-properties"#));
        if bits & 1 != 0 {
            out.push_str(r#" fo:font-weight="bold" style:font-weight-asian="bold" style:font-weight-complex="bold""#);
        }
        if bits & 2 != 0 {
            out.push_str(r#" fo:font-style="italic" style:font-style-asian="italic" style:font-style-complex="italic""#);
        }
        if bits & 4 != 0 {
            out.push_str(r#" style:text-position="super 58%""#);
        }
        if bits & 8 != 0 {
            out.push_str(r#" style:text-position="sub 58%""#);
        }
        out.push_str("/></style:style>");
    }
    out
}

fn insert_styles(xml: &mut String, root: Node<'_, '_>, defs: &str) -> Result<()> {
    if defs.is_empty() {
        return Ok(());
    }
    let body = body(root)?.parent_element().ok_or(BAD)?;
    let auto = root
        .children()
        .find(|n| n.has_tag_name((OFFICE, "automatic-styles")));
    if let Some(n) = auto {
        let range = n.range();
        if range.end > body.range().start {
            return Err(BAD);
        }
        let text = xml.get(range.clone()).ok_or(BAD)?;
        if let Some(end) = text.rfind("</") {
            xml.insert_str(range.start + end, defs);
        } else {
            let name = text
                .get(1..)
                .and_then(|v| v.split([' ', '/', '\n', '\t', '\r']).next())
                .ok_or(BAD)?;
            xml.replace_range(range.end - 2..range.end, &format!(">{defs}</{name}>"));
        }
    } else {
        xml.insert_str(body.range().start, &format!(r#"<office:automatic-styles xmlns:office="{OFFICE}">{defs}</office:automatic-styles>"#));
    }
    Ok(())
}

pub(crate) fn rewrite(parts: &mut Parts, mut pending: &[Cut], rendered: &Rendered) -> Result<()> {
    let old = package::text(parts, CONTENT)?;
    let doc = package::parse(old)?;
    let text = body(doc.root_element())?;
    let end = text.range().start + old[text.range()].rfind("</").ok_or(BAD)?;
    let prefix = style_name(parts, &doc)?;
    let mut styles = BTreeSet::new();
    let mut out = String::with_capacity(old.len());
    let mut offset = 0;
    let mut emitted = 0;
    for n in text.descendants() {
        if pending.is_empty() {
            break;
        }
        let range = n.range();
        let count = pending.partition_point(|cut| cut.element == range.start);
        if count == 0 {
            continue;
        }
        let (cuts, rest) = pending.split_at(count);
        pending = rest;
        out.push_str(old.get(offset..range.start).ok_or(BAD)?);
        offset = range.end;
        if n.has_tag_name((TEXT, "s")) {
            // The brackets are text, so an explicit space in the marker is
            // necessarily a whole continuation fragment.
            if cuts.len() != 1 || cuts[0].insert.is_some() {
                return Err(BAD);
            }
            continue;
        }
        let value = n.text().filter(|_| n.is_text()).ok_or(BAD)?;
        let mut cursor = 0;
        for cut in cuts {
            out.push_str(&escape(value.get(cursor..cut.local.start).ok_or(BAD)?));
            if let Some(index) = cut.insert {
                let runs = rendered.citations.get(index).ok_or(Error::Invalid)?;
                line(&mut out, runs, &mut styles, &prefix)?;
                emitted += 1;
            }
            cursor = cut.local.end;
        }
        out.push_str(&escape(value.get(cursor..).ok_or(BAD)?));
        bounded(&out)?;
    }
    if !pending.is_empty() || emitted != rendered.citations.len() {
        return Err(Error::Invalid);
    }
    out.push_str(old.get(offset..end).ok_or(BAD)?);
    for entry in &rendered.bibliography {
        out.push_str(&format!(r#"<text:p xmlns:text="{TEXT}">"#));
        line(&mut out, entry, &mut styles, &prefix)?;
        out.push_str("</text:p>");
    }
    out.push_str(&old[end..]);
    insert_styles(&mut out, doc.root_element(), &definitions(&styles, &prefix))?;
    package::replace(parts, CONTENT, out)?;
    discard_thumbnail(parts)
}

// Writer's cached cover can expose the first page of an unformatted draft.
// Preserve other manifest entries and all unrelated metadata verbatim.
fn discard_thumbnail(parts: &mut Parts) -> Result<()> {
    parts.remove(THUMBNAIL);
    let old = package::text(parts, DIRECTORY)?;
    let manifest = package::parse(old)?;
    let mut offset = 0;
    let mut out = String::new();
    for entry in manifest.root_element().children().filter(|n| {
        n.has_tag_name((MANIFEST, "file-entry"))
            && n.attribute((MANIFEST, "full-path")) == Some(THUMBNAIL)
    }) {
        let range = entry.range();
        out.push_str(&old[offset..range.start]);
        offset = range.end;
    }
    if offset != 0 {
        out.push_str(&old[offset..]);
        package::replace(parts, DIRECTORY, out)?;
    }
    Ok(())
}
