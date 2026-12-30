//! Keep the original XML outside the checked field intervals.
use crate::{
    Error, Field, Inventory, Rendered, Result, Run,
    package::{self, DOC, Parts},
};
use reference_word::field::Citation;
use roxmltree::Node;
use std::ops::Range;

pub(super) const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const BAD: Error = Error::Unsupported;

pub(super) struct Span {
    full: Range<usize>,
    pub(super) result: Range<usize>,
    lock: (Range<usize>, String),
    pub(super) citation: Option<usize>,
    control: Option<[Range<usize>; 2]>,
}

pub(super) fn kind<'a>(node: Node<'a, 'a>) -> &'a str {
    if node.tag_name().namespace() == Some(W) {
        node.tag_name().name()
    } else {
        ""
    }
}

fn run<'a>(node: Node<'a, 'a>) -> Result<Node<'a, 'a>> {
    let r = node.parent_element().ok_or(BAD)?;
    if kind(r) != "r"
        || r.children()
            .any(|n| n.is_element() && n != node && kind(n) != "rPr")
    {
        return Err(BAD);
    }
    Ok(r)
}

fn classify(code: &str) -> Result<Option<Vec<String>>> {
    let mut words = code.split_whitespace();
    let first = words.next().ok_or(BAD)?.to_ascii_uppercase();
    match first.as_str() {
        "CITATION" => Ok(Some(Citation::parse(code).map_err(|_| BAD)?.tags)),
        "BIBLIOGRAPHY" => {
            let mut merge = false;
            let mut locale = false;
            while let Some(s) = words.next() {
                match s.to_ascii_lowercase().as_str() {
                    r"\l" if !locale && words.next().is_some_and(|n| n.parse::<u32>().is_ok()) => {
                        locale = true
                    }
                    r"\*"
                        if !merge
                            && words
                                .next()
                                .is_some_and(|n| n.eq_ignore_ascii_case("MERGEFORMAT")) =>
                    {
                        merge = true
                    }
                    _ => return Err(BAD),
                }
            }
            Ok(Some(vec![]))
        }
        "ADDIN" | "EN.CITE" | "EN.REFLIST" => Err(Error::Foreign),
        "PAGE" | "NUMPAGES" | "SECTIONPAGES" | "SECTION" | "HYPERLINK" | "PAGEREF" | "REF"
        | "SEQ" | "DATE" | "TIME" | "AUTHOR" | "TITLE" | "STYLEREF" | "FILENAME"
        | "DOCPROPERTY" => Ok(None),
        _ => Err(BAD),
    }
}

fn locked(node: Node<'_, '_>, xml: &str) -> Result<(bool, Range<usize>, String)> {
    if let Some(attr) = node.attribute_node((W, "fldLock")) {
        let old = match attr.value() {
            "true" | "1" | "on" => true,
            "false" | "0" | "off" => false,
            _ => return Err(BAD),
        };
        return Ok((old, attr.range_value(), "1".into()));
    }
    let start = node.range().start;
    let end = start
        + xml[node.range()]
            .find([' ', '\n', '\t', '\r', '/', '>'])
            .ok_or(BAD)?;
    let prefix = node.lookup_prefix(W).ok_or(BAD)?;
    Ok((false, end..end, format!(" {prefix}:fldLock=\"1\"")))
}

fn interval<'a, 'input>(
    nodes: &'a [Node<'input, 'input>],
    range: &Range<usize>,
) -> &'a [Node<'input, 'input>] {
    let first = nodes.partition_point(|n| n.range().start < range.start);
    let last = nodes.partition_point(|n| n.range().start < range.end);
    &nodes[first..last]
}

fn display(nodes: &[Node<'_, '_>]) -> Result<String> {
    let mut text = String::new();
    let mut skip = 0;
    for &n in nodes {
        if n.range().start < skip {
            continue;
        }
        match kind(n) {
            "t" => text.push_str(n.text().unwrap_or_default()),
            "br" if n.attribute((W, "type")).is_none_or(|t| t == "textWrapping") => text.push('\n'),
            "p" | "cr" => text.push('\n'),
            "tab" => text.push('\t'),
            "r" | "proofErr" | "lastRenderedPageBreak" => {}
            "rPr" | "pPr" => skip = n.range().end,
            _ => return Err(BAD),
        }
    }
    Ok(text)
}

// Word can surround native fields with a matching inline or block content
// control. Remove its markup only in a static copy, keeping the display and
// complete paragraphs. A user's own controls are outside this contract.
fn control(begin: Node<'_, '_>, bibliography: bool) -> Result<Option<[Range<usize>; 2]>> {
    let mut controls = begin.ancestors().filter(|&n| kind(n) == "sdt");
    let Some(sdt) = controls.next() else {
        return Ok(None);
    };
    let content = sdt
        .children()
        .find(|&n| kind(n) == "sdtContent")
        .ok_or(BAD)?;
    let props = sdt.children().find(|&n| kind(n) == "sdtPr").ok_or(BAD)?;
    let expected = if bibliography {
        "bibliography"
    } else {
        "citation"
    };
    if controls.next().is_some()
        || !props.children().any(|n| kind(n) == expected)
        || props
            .children()
            .any(|n| matches!(kind(n), "lock" | "dataBinding"))
        || !begin.ancestors().any(|n| n == content)
        || content
            .descendants()
            .filter(|&n| {
                kind(n) == "fldSimple"
                    || (kind(n) == "fldChar" && n.attribute((W, "fldCharType")) == Some("begin"))
            })
            .count()
            != 1
    {
        return Err(BAD);
    }
    let start = content.first_child().ok_or(BAD)?.range().start;
    let end = content.last_child().ok_or(BAD)?.range().end;
    Ok(Some([sdt.range().start..start, end..sdt.range().end]))
}

pub(super) fn scan(parts: &Parts, info: &mut Inventory) -> Result<Vec<Span>> {
    let mut spans = vec![];
    for path in parts.keys().filter(|p| package::word_xml(p)) {
        let xml = package::text(parts, path)?;
        let doc = package::parse(xml)?;
        if path == DOC
            && (!doc.root_element().has_tag_name((W, "document"))
                || doc
                    .root_element()
                    .children()
                    .filter(|&n| kind(n) == "body")
                    .count()
                    != 1)
        {
            return Err(Error::Invalid);
        }
        let nodes = doc
            .descendants()
            .filter(|n| n.is_element())
            .collect::<Vec<_>>();
        let mut events = vec![];
        for &n in &nodes {
            match kind(n) {
                "fldSimple" | "fldChar" | "instrText" => events.push(n),
                // Editors may keep these settings after the user switches
                // them off. Still reject actual revisions throughout the file.
                "trackRevisions"
                    if matches!(n.attribute((W, "val")), Some("0" | "false" | "off")) => {}
                "documentProtection"
                    if matches!(n.attribute((W, "enforcement")), Some("0" | "false" | "off")) => {}
                "ins" | "del" | "moveFrom" | "moveTo" | "delInstrText" | "delText" | "cellIns"
                | "cellDel" | "cellMerge" | "documentProtection" | "trackRevisions"
                | "altChunk" | "object" | "subDoc" | "mailMerge" => {
                    return Err(BAD);
                }
                name if name.ends_with("Change") => return Err(BAD),
                _ => {}
            }
        }
        let mut events = events.into_iter().peekable();
        while let Some(begin) = events.next() {
            let (code, full, result) = match kind(begin) {
                "fldSimple" => {
                    let code = begin.attribute((W, "instr")).ok_or(BAD)?.to_owned();
                    if events
                        .peek()
                        .is_some_and(|n| n.range().start < begin.range().end)
                    {
                        return Err(BAD);
                    }
                    if classify(&code)?.is_none() {
                        continue;
                    }
                    let start = begin.first_child().ok_or(BAD)?.range().start;
                    let end = begin.last_child().ok_or(BAD)?.range().end;
                    (code, begin.range(), start..end)
                }
                "fldChar" if begin.attribute((W, "fldCharType")) == Some("begin") => {
                    let mut code = String::new();
                    let separate = loop {
                        let event = events.next().ok_or(BAD)?;
                        match kind(event) {
                            "instrText" => code.push_str(event.text().unwrap_or_default()),
                            "fldChar"
                                if event.attribute((W, "fldCharType")) == Some("separate") =>
                            {
                                break event;
                            }
                            _ => return Err(BAD),
                        }
                    };
                    let end = events.next().ok_or(BAD)?;
                    if kind(end) != "fldChar" || end.attribute((W, "fldCharType")) != Some("end") {
                        return Err(BAD);
                    }
                    if classify(&code)?.is_none() {
                        continue;
                    }
                    let (first, mid, last) = (run(begin)?, run(separate)?, run(end)?);
                    let p = first.parent_element().ok_or(BAD)?;
                    let q = last.parent_element().ok_or(BAD)?;
                    if first.range().end > mid.range().start
                        || mid.range().end > last.range().start
                        || mid.parent_element() != Some(p)
                        || !matches!(kind(p), "p" | "sdtContent")
                        || kind(q) != kind(p)
                        || p.parent() != q.parent()
                    {
                        return Err(BAD);
                    }
                    let prefix = first.range().end..mid.range().start;
                    for &n in interval(&nodes, &prefix) {
                        if !matches!(kind(n), "r" | "rPr" | "instrText" | "proofErr")
                            && !n.ancestors().any(|a| kind(a) == "rPr")
                        {
                            return Err(BAD);
                        }
                    }
                    (
                        code,
                        first.range().start..last.range().end,
                        mid.range().end..last.range().start,
                    )
                }
                _ => return Err(BAD),
            };
            if path != DOC
                || !begin.ancestors().any(|n| kind(n) == "body")
                || begin.ancestors().any(|n| {
                    matches!(
                        kind(n),
                        "txbxContent" | "hyperlink" | "smartTag" | "customXml"
                    ) || n.tag_name().name() == "AlternateContent"
                })
            {
                return Err(BAD);
            }
            let tags = classify(&code)?.ok_or(BAD)?;
            let (locked, range, patch) = locked(begin, xml)?;
            let content = interval(&nodes, &result);
            if !tags.is_empty() && content.iter().any(|&n| kind(n) == "p") {
                return Err(BAD);
            }
            if content.iter().any(|&n| kind(n) == "sectPr") {
                return Err(BAD);
            }
            let field = Field {
                code,
                tags,
                text: display(content)?,
                locked,
            };
            let citation = if field.tags.is_empty() {
                if info.bibliography.replace(field).is_some() {
                    return Err(BAD);
                }
                None
            } else {
                info.citations.push(field);
                Some(info.citations.len() - 1)
            };
            spans.push(Span {
                full,
                result,
                lock: (range, patch),
                citation,
                control: control(begin, citation.is_none())?,
            });
        }
    }
    Ok(spans)
}

pub(super) fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('\r', "&#13;")
}

fn emit(out: &mut String, line: &[Run]) -> Result<()> {
    if !line.iter().any(|r| !r.text.trim().is_empty()) {
        return Err(Error::Invalid);
    }
    for run in line {
        if run.superscript && run.subscript {
            return Err(Error::Invalid);
        }
        out.push_str(&format!(r#"<w:r xmlns:w="{W}"><w:rPr>"#));
        if run.bold {
            out.push_str("<w:b/>");
        }
        if run.italic {
            out.push_str("<w:i/>");
        }
        if run.superscript {
            out.push_str(r#"<w:vertAlign w:val="superscript"/>"#);
        }
        if run.subscript {
            out.push_str(r#"<w:vertAlign w:val="subscript"/>"#);
        }
        out.push_str(r#"</w:rPr><w:t xml:space="preserve">"#);
        out.push_str(&escape(&run.text));
        out.push_str("</w:t></w:r>");
        if out.len() > 16 * 1024 * 1024 {
            return Err(Error::TooLarge);
        }
    }
    Ok(())
}

fn bibliography(out: &mut String, text: &Rendered) -> Result<()> {
    if text.bibliography.is_empty() {
        return Err(Error::Invalid);
    }
    for (n, line) in text.bibliography.iter().enumerate() {
        if n != 0 {
            out.push_str(&format!(r#"<w:r xmlns:w="{W}"><w:br/></w:r>"#));
        }
        emit(out, line)?;
    }
    Ok(())
}

#[derive(Clone, Copy)]
pub(super) enum Output<'a> {
    Locked(&'a Rendered),
    Editable(&'a Rendered),
    Static(Option<&'a Rendered>),
}

impl<'a> Output<'a> {
    fn display(self) -> Option<&'a Rendered> {
        match self {
            Self::Locked(r) | Self::Editable(r) => Some(r),
            Self::Static(r) => r,
        }
    }
}

fn append_bibliography(out: &mut String, text: &Rendered, mode: Output<'_>) -> Result<()> {
    let doc = package::parse(out)?;
    let body = doc
        .root_element()
        .children()
        .find(|&n| kind(n) == "body")
        .ok_or(BAD)?;
    let last = body.last_element_child().ok_or(BAD)?;
    let end = if kind(last) == "sectPr" {
        last.range().start
    } else {
        last.range().end
    };
    let mut field = format!(r#"<w:p xmlns:w="{W}">"#);
    let plain = matches!(mode, Output::Static(_));
    if !plain {
        let lock = u8::from(matches!(mode, Output::Locked(_)));
        field.push_str(&format!(r#"<w:r><w:fldChar w:fldCharType="begin" w:fldLock="{lock}"/></w:r><w:r><w:instrText xml:space="preserve"> BIBLIOGRAPHY </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r>"#));
    }
    bibliography(&mut field, text)?;
    if !plain {
        field.push_str(r#"<w:r><w:fldChar w:fldCharType="end"/></w:r>"#);
    }
    field.push_str("</w:p>");
    out.insert_str(end, &field);
    Ok(())
}

pub(super) fn rewrite(parts: &mut Parts, spans: &[Span], mode: Output<'_>) -> Result<Inventory> {
    let old = package::text(parts, DOC)?;
    let mut out = String::new();
    let mut offset = 0;
    for span in spans {
        if offset > span.full.start {
            return Err(BAD);
        }
        let plain = matches!(mode, Output::Static(_));
        if plain {
            if let Some([prefix, _]) = &span.control {
                if offset > prefix.start || prefix.end > span.full.start {
                    return Err(BAD);
                }
                out.push_str(&old[offset..prefix.start]);
                offset = prefix.end;
            }
            out.push_str(&old[offset..span.full.start]);
        } else if matches!(mode, Output::Locked(_)) {
            let (lock, attr) = &span.lock;
            out.push_str(&old[offset..lock.start]);
            out.push_str(attr);
            out.push_str(&old[lock.end..span.result.start]);
        } else {
            out.push_str(&old[offset..span.result.start]);
        }
        match (mode.display(), span.citation) {
            (Some(text), Some(i)) => emit(&mut out, text.citations.get(i).ok_or(Error::Invalid)?)?,
            (Some(text), None) => bibliography(&mut out, text)?,
            (None, _) => out.push_str(&old[span.result.clone()]),
        }
        offset = if plain {
            span.full.end
        } else {
            span.result.end
        };
        if plain && let Some([_, suffix]) = &span.control {
            if offset > suffix.start {
                return Err(BAD);
            }
            out.push_str(&old[offset..suffix.start]);
            offset = suffix.end;
        }
    }
    out.push_str(&old[offset..]);
    if let Some(text) = mode.display() {
        if text.citations.len() != spans.iter().filter(|s| s.citation.is_some()).count() {
            return Err(Error::Invalid);
        }
        if !text.bibliography.is_empty() && !spans.iter().any(|s| s.citation.is_none()) {
            append_bibliography(&mut out, text, mode)?;
        }
    }
    package::replace(parts, DOC, out)?;
    let mut info = Inventory::default();
    scan(parts, &mut info)?;
    match mode {
        Output::Static(_) if !info.citations.is_empty() || info.bibliography.is_some() => {
            return Err(Error::Invalid);
        }
        Output::Editable(t) | Output::Locked(t) if info.citations.len() != t.citations.len() => {
            return Err(Error::Invalid);
        }
        _ => {}
    }
    Ok(info)
}
