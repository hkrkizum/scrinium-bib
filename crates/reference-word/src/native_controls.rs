//! Match native Word citation wrappers against independent COM field reads.

use roxmltree::{Document, Node, ParsingOptions};
use std::collections::HashMap;

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const PKG: &str = "http://schemas.microsoft.com/office/2006/xmlPackage";

/// Check the main story's complete set of native control IDs and field codes.
/// The caller separately verifies the corresponding live COM fields and ranges.
pub fn verify(xml: &str, controls: &[(String, String)]) -> bool {
    if xml.len() > 32 * 1024 * 1024 || xml.contains("<!DOCTYPE") {
        return false;
    }
    let options = ParsingOptions {
        nodes_limit: 500_000,
        ..Default::default()
    };
    Document::parse_with_options(xml, options)
        .is_ok_and(|doc| matches_story(doc.root_element(), controls).is_some())
}

fn one<T>(mut items: impl Iterator<Item = T>) -> Option<T> {
    let item = items.next()?;
    items.next().is_none().then_some(item)
}

fn kind<'a>(node: Node<'a, '_>) -> &'a str {
    if node.tag_name().namespace() == Some(W) {
        node.tag_name().name()
    } else {
        ""
    }
}

fn matches_story(mut root: Node<'_, '_>, controls: &[(String, String)]) -> Option<()> {
    if root.has_tag_name((PKG, "package")) {
        let part = one(root.children().filter(|n| {
            n.has_tag_name((PKG, "part"))
                && n.attribute((PKG, "name")) == Some("/word/document.xml")
        }))?;
        let data = one(part.children().filter(Node::is_element))?;
        if !data.has_tag_name((PKG, "xmlData")) {
            return None;
        }
        root = one(data.children().filter(Node::is_element))?;
    }
    let body = one(root.children().filter(|&n| kind(n) == "body"))?;
    if kind(root) != "document" {
        return None;
    }
    let mut expected = HashMap::new();
    for (id, code) in controls {
        if !id.bytes().all(|b| b.is_ascii_digit())
            || expected
                .insert(id.parse::<u32>().ok()?, code.trim())
                .is_some()
        {
            return None;
        }
    }
    for sdt in body.descendants().filter(|&n| kind(n) == "sdt") {
        if sdt
            .ancestors()
            .skip(1)
            .take_while(|&n| n != body)
            .any(|n| !matches!(kind(n), "p" | "tbl" | "tr" | "tc"))
        {
            return None;
        }
        let (id, marker, code) = control(sdt)?;
        let live = expected.remove(&id)?;
        let code = code.trim();
        let keyword = code.split_whitespace().next()?;
        if !keyword.eq_ignore_ascii_case(marker)
            || !live
                .split_whitespace()
                .next()?
                .eq_ignore_ascii_case(keyword)
            || live.get(keyword.len()..)? != &code[keyword.len()..]
        {
            return None;
        }
    }
    expected.is_empty().then_some(())
}

fn blank(node: Node<'_, '_>) -> bool {
    node.is_text() && node.text().is_some_and(|s| s.trim().is_empty())
}

// Formatting may contain nested properties, but not content or instructions.
fn formatting(node: Node<'_, '_>) -> bool {
    node.descendants().skip(1).all(|n| {
        blank(n)
            || n.is_element()
                && !matches!(
                    n.tag_name().name(),
                    "fldSimple" | "fldChar" | "instrText" | "t" | "sdt" | "dataBinding" | "lock"
                )
    })
}

fn control<'a>(sdt: Node<'a, '_>) -> Option<(u32, &'a str, String)> {
    let mut elements = sdt.children().filter(|&n| !blank(n));
    let props = elements.next()?;
    if kind(props) != "sdtPr" {
        return None;
    }
    let mut id = None;
    let mut marker = None;
    for p in props.children().filter(|&n| !blank(n)) {
        match kind(p) {
            "id" if id.is_none() && !p.has_children() => {
                // COM's unsigned ID and Word's signed w:val share the same bits.
                let value = p.attribute((W, "val"))?;
                id = Some(if value.starts_with('-') {
                    value.parse::<i32>().ok()? as u32
                } else {
                    value.parse::<u32>().ok()?
                });
            }
            name @ ("citation" | "bibliography") if marker.is_none() && !p.has_children() => {
                marker = Some(name);
            }
            "rPr" if formatting(p) => (),
            _ => return None,
        }
    }
    let mut content = elements.next()?;
    if kind(content) == "sdtEndPr" && formatting(content) {
        content = elements.next()?;
    }
    if kind(content) != "sdtContent" || elements.next().is_some() {
        return None;
    }
    let mut phase = Phase::Before;
    let mut code = String::new();
    phase.read(content, &mut code)?;
    if phase != Phase::Done {
        return None;
    }
    Some((id?, marker?, code))
}

#[derive(PartialEq)]
enum Phase {
    Before,
    Instruction,
    Result,
    Done,
}

impl Phase {
    // The only recursion is sdtContent -> optional p -> optional fldSimple -> r.
    fn read(&mut self, parent: Node<'_, '_>, code: &mut String) -> Option<()> {
        for n in parent.children().filter(|&n| !blank(n)) {
            match (kind(parent), kind(n)) {
                ("sdtContent", "p") | ("sdtContent" | "p" | "fldSimple", "r") => {
                    self.read(n, code)?
                }
                ("p", "pPr") | ("r", "rPr") if formatting(n) => (),
                ("sdtContent" | "p", "fldSimple") if *self == Self::Before => {
                    code.push_str(n.attribute((W, "instr"))?);
                    *self = Self::Result;
                    self.read(n, code)?;
                    if *self != Self::Result {
                        return None;
                    }
                    *self = Self::Done;
                }
                ("r", "fldChar") if !n.has_children() => {
                    *self = match (&*self, n.attribute((W, "fldCharType"))?) {
                        (Self::Before, "begin") => Self::Instruction,
                        (Self::Instruction, "separate") => Self::Result,
                        (Self::Result, "end") => Self::Done,
                        _ => return None,
                    };
                }
                ("r", "instrText") if *self == Self::Instruction => {
                    for text in n.children() {
                        if !text.is_text() {
                            return None;
                        }
                        code.push_str(text.text()?);
                    }
                }
                ("r", "t") if *self == Self::Result && n.children().all(|c| c.is_text()) => (),
                ("r", "tab" | "br" | "cr" | "lastRenderedPageBreak")
                    if *self == Self::Result && !n.has_children() => {}
                ("sdtContent" | "p", "proofErr") if !n.has_children() => (),
                _ => return None,
            }
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CITATION: &str = r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r>
        <w:r><w:instrText xml:space="preserve"> CITATION </w:instrText></w:r>
        <w:r><w:instrText>SCR1 \l 1041 </w:instrText></w:r>
        <w:r><w:fldChar w:fldCharType="separate"/></w:r>
        <w:r><w:rPr><w:i/></w:rPr><w:t>(Kiri, 2024)</w:t></w:r>
        <w:r><w:fldChar w:fldCharType="end"/></w:r>"#;
    const CODE: &str = r"citation SCR1 \l 1041";
    const LIST: &str = r#"<w:p><w:fldSimple w:instr=" BIBLIOGRAPHY "><w:r><w:t>Kiri</w:t></w:r></w:fldSimple></w:p>"#;

    fn wrapper(id: &str, marker: &str, text: &str) -> String {
        format!(
            r#"<w:sdt><w:sdtPr><w:id w:val="{id}"/><w:{marker}/></w:sdtPr><w:sdtContent>{text}</w:sdtContent></w:sdt>"#
        )
    }

    fn document(body: &str) -> String {
        format!(r#"<w:document xmlns:w="{W}"><w:body>{body}</w:body></w:document>"#)
    }

    fn sample(field: &str) -> String {
        document(&format!("<w:p>{}</w:p>", wrapper("-2", "citation", field)))
    }

    fn pair() -> (String, String) {
        ("4294967294".into(), CODE.into())
    }

    #[test]
    fn main_story_matches_native_markers_ids_and_code_across_runs() {
        let doc = document(&format!(
            "<w:p>{}</w:p>{}",
            wrapper("-2", "citation", CITATION),
            wrapper("9", "bibliography", LIST)
        ));
        let controls = [("9".into(), "BIBLIOGRAPHY".into()), pair()];
        assert!(verify(&doc, &controls));
        let part = format!(
            r#"<pkg:part pkg:name="/word/document.xml"><pkg:xmlData>{doc}</pkg:xmlData></pkg:part>"#
        );
        let package =
            |inside: &str| format!(r#"<pkg:package xmlns:pkg="{PKG}">{inside}</pkg:package>"#);
        let ignored = part.replace("document.xml", "header1.xml");
        assert!(verify(&package(&format!("{ignored}{part}")), &controls));
        assert!(!verify(&package(&ignored), &controls));
        assert!(!verify(&package(&part.repeat(2)), &controls));
        assert!(!verify(&doc, &[pair()]));
        assert!(!verify(&doc, &[pair(), pair()]));
        assert!(!verify(&doc.replace("val=\"9\"", "val=\"-2\""), &controls));
    }

    #[test]
    fn native_markers_do_not_authorize_ambiguous_or_modified_controls() {
        let xml = sample(CITATION);
        assert!(verify(&xml, &[pair()]));
        for (old, new) in [
            ("-2", "-2147483649"),
            ("-2", "4294967296"),
            ("-2", "5"),
            ("w:citation", "w:bibliography"),
            ("<w:citation/>", "<w:text/>"),
            ("<w:citation/>", "<w:citation/><w:bibliography/>"),
            ("<w:citation/>", "<w:citation/><w:lock/>"),
            ("<w:citation/>", "<w:citation/><w:dataBinding/>"),
            ("<w:citation/>", "<w:citation/><w:id w:val=\"1\"/>"),
            ("SCR1", "scr1"),
            ("SCR1", " SCR1"),
            ("separate", "begin"),
            ("end\"", "separate\""),
            (W, "urn:wrong"),
        ] {
            assert!(!verify(&xml.replace(old, new), &[pair()]), "{new}");
        }
        assert!(!verify(&format!("<!DOCTYPE x>{xml}"), &[pair()]));
        assert!(!verify(&xml, &[("-2".into(), CODE.into())]));
    }

    #[test]
    fn reject_extra_text_nested_controls_and_multiple_fields() {
        let text = "<w:r><w:t>other</w:t></w:r>";
        for invalid in [
            format!("{text}{CITATION}"),
            format!("{CITATION}{text}"),
            CITATION.repeat(2),
            wrapper("1", "citation", CITATION),
            CITATION.replace("(Kiri, 2024)", "<w:fldSimple w:instr=\"PAGE\"/>"),
            CITATION.replace("<w:i/>", "<w:instrText>ignored</w:instrText>"),
            CITATION.replace("SCR1", "<w:t>SCR1</w:t>"),
        ] {
            assert!(!verify(&sample(&invalid), &[pair()]));
        }
    }
}
