//! Match native Word citation wrappers against independent COM field reads.

use roxmltree::{Document, Node, ParsingOptions};
use std::collections::{HashMap, HashSet};

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const PKG: &str = "http://schemas.microsoft.com/office/2006/xmlPackage";

/// Check the main story's complete set of native control IDs and field codes.
/// The caller separately verifies the corresponding live COM fields and ranges.
pub fn verify(xml: &str, controls: &[(String, String)]) -> bool {
    let mut expected = HashMap::new();
    for (id, code) in controls {
        if !id.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        let Ok(id) = id.parse::<u32>() else {
            return false;
        };
        if expected.insert(id, code.as_str()).is_some() {
            return false;
        }
    }
    matches_story(xml, false, |id| expected.remove(&id?)).is_some() && expected.is_empty()
}

/// Require a complete match when Word omits its own controls from enumeration.
/// Supply all native field codes in main-story order, including the bibliography.
pub fn verify_implicit(xml: &str, codes: &[&str]) -> bool {
    if codes.is_empty() {
        return false;
    }
    let mut ids = HashSet::new();
    let mut expected = codes.iter().copied();
    matches_story(xml, true, |id| {
        if let Some(id) = id
            && !ids.insert(id)
        {
            return None;
        }
        expected.next()
    })
    .is_some()
        && !ids.is_empty()
        && expected.next().is_none()
}

fn bare_field(n: Node<'_, '_>) -> bool {
    matches!(
        kind(n),
        "fldSimple" | "fldChar" | "instrText" | "delInstrText"
    ) && !n.ancestors().any(|p| kind(p) == "sdt")
}

// Word can wrap each citation but leave its bibliography as a single
// top-level field spanning whole paragraphs. Require the entire structure,
// including the end marker, before consuming its one live field code.
fn bare_list<'a, 'input: 'a>(
    mut paragraph: Node<'a, 'input>,
    blocks: &mut impl Iterator<Item = Node<'a, 'input>>,
) -> Option<String> {
    let mut phase = Phase::Before;
    let mut code = String::new();
    loop {
        if kind(paragraph) != "p"
            || paragraph
                .descendants()
                .any(|n| n.has_attribute((W, "fldLock")))
        {
            return None;
        }
        phase.read(paragraph, &mut code)?;
        match phase {
            Phase::Done => return Some(code),
            Phase::Result => paragraph = blocks.next()?,
            _ => return None,
        }
    }
}

fn check_code(marker: &str, code: &str, live: &str) -> Option<()> {
    let code = code.trim();
    let live = live.trim();
    let keyword = code.split_whitespace().next()?;
    (keyword.eq_ignore_ascii_case(marker)
        && live
            .split_whitespace()
            .next()?
            .eq_ignore_ascii_case(keyword)
        && live.get(keyword.len()..)? == &code[keyword.len()..])
        .then_some(())
}

fn matches_story<'a>(
    xml: &str,
    implicit: bool,
    mut expected: impl FnMut(Option<u32>) -> Option<&'a str>,
) -> Option<()> {
    if xml.len() > 32 * 1024 * 1024 || xml.contains("<!DOCTYPE") {
        return None;
    }
    let options = ParsingOptions {
        nodes_limit: 500_000,
        ..Default::default()
    };
    let doc = Document::parse_with_options(xml, options).ok()?;
    let body = body(doc.root_element())?;
    let mut list = false;
    let mut blocks = body.children().filter(|&n| !blank(n));
    while let Some(block) = blocks.next() {
        if implicit && block.descendants().any(bare_field) {
            if list {
                return None;
            }
            let code = bare_list(block, &mut blocks)?;
            check_code("bibliography", &code, expected(None)?)?;
            list = true;
            continue;
        }
        for n in block.descendants().filter(|&n| kind(n) == "sdt") {
            if n.ancestors()
                .skip(1)
                .take_while(|&n| n != body)
                .any(|n| !matches!(kind(n), "p" | "tbl" | "tr" | "tc"))
            {
                return None;
            }
            let (id, marker, code) = control(n)?;
            if implicit && marker == "bibliography" {
                if list {
                    return None;
                }
                list = true;
            }
            check_code(marker, &code, expected(Some(id))?)?;
        }
    }
    Some(())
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

fn body<'a, 'b>(mut root: Node<'a, 'b>) -> Option<Node<'a, 'b>> {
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
    if kind(root) != "document" {
        return None;
    }
    one(root.children().filter(|&n| kind(n) == "body"))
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
                    "fldSimple"
                        | "fldChar"
                        | "instrText"
                        | "delInstrText"
                        | "t"
                        | "sdt"
                        | "dataBinding"
                        | "lock"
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
    const BARE: &str = r#"<w:p><w:pPr><w:pStyle w:val="Bibliography"/></w:pPr>
        <w:r><w:rPr><w:noProof/></w:rPr><w:fldChar w:fldCharType="begin"/></w:r>
        <w:r><w:instrText xml:space="preserve"> BIBLIO</w:instrText></w:r>
        <w:r><w:instrText>GRAPHY  </w:instrText></w:r>
        <w:r><w:fldChar w:fldCharType="separate"/></w:r>
        <w:r><w:t>Aster</w:t></w:r></w:p>
        <w:p><w:r><w:rPr><w:i/></w:rPr><w:t>Birch</w:t></w:r></w:p>
        <w:p><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>"#;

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
    fn implicit_controls_require_the_complete_ordered_story() {
        let a = wrapper("-2", "citation", CITATION);
        let b = wrapper("5", "citation", &CITATION.replace("SCR1", "SCR2"));
        let again = wrapper("6", "citation", CITATION);
        let list = wrapper("7", "bibliography", LIST);
        let doc = document(&format!("<w:p>{a}{b}{again}</w:p>{list}"));
        let other = r"CITATION SCR2 \l 1041";
        let codes = [CODE, other, CODE, "BIBLIOGRAPHY"];
        assert!(verify_implicit(&doc, &codes));
        assert!(!verify_implicit(&doc, &[other, CODE, CODE, "BIBLIOGRAPHY"]));
        assert!(!verify_implicit(&doc, &codes[..3]));
        assert!(!verify_implicit(
            &doc,
            &[CODE, other, CODE, CODE, "BIBLIOGRAPHY"]
        ));
        assert!(!verify_implicit(
            &doc.replace("val=\"5\"", "val=\"4294967294\""),
            &codes
        ));
        assert!(!verify_implicit(&document(""), &[]));
        assert!(!verify_implicit(&sample(CITATION), &[""]));
        assert!(!verify_implicit(
            &document(&list.repeat(2).replacen("val=\"7\"", "val=\"8\"", 1)),
            &["BIBLIOGRAPHY"; 2]
        ));
    }

    #[test]
    fn implicit_citations_can_surround_one_bare_word_bibliography() {
        let a = wrapper("-2", "citation", CITATION).replace(
            "<w:sdtPr>",
            "<w:sdtPr><w:rPr><w:rFonts w:ascii=\"Arial\"/></w:rPr>",
        );
        let b = wrapper("5", "citation", &CITATION.replace("SCR1", "SCR2"));
        let again = wrapper("6", "citation", CITATION);
        let other = r"CITATION SCR2 \l 1041";
        for list in [BARE, LIST] {
            let doc = document(&format!("<w:p>{a}{b}{again}</w:p>{list}"));
            assert!(verify_implicit(&doc, &[CODE, other, CODE, "BIBLIOGRAPHY"]));
            assert!(!verify_implicit(&doc, &[CODE, other, CODE]));
            let doc = document(&format!("<w:p>{a}</w:p>{list}<w:p>{b}</w:p>"));
            assert!(verify_implicit(&doc, &[CODE, "BIBLIOGRAPHY", other]));
            assert!(!verify_implicit(&doc, &[CODE, other, "BIBLIOGRAPHY"]));
            assert!(!verify_implicit(
                &doc,
                &[CODE, r"BIBLIOGRAPHY \l 1041", other]
            ));
        }
    }

    #[test]
    fn bare_list_does_not_authorize_missing_nested_or_unverified_controls() {
        let a = wrapper("-2", "citation", CITATION);
        for extra in [
            BARE.to_owned(),
            LIST.to_owned(),
            wrapper("9", "bibliography", LIST),
        ] {
            let doc = document(&format!("<w:p>{a}</w:p>{extra}{BARE}"));
            assert!(!verify_implicit(
                &doc,
                &[CODE, "BIBLIOGRAPHY", "BIBLIOGRAPHY"]
            ));
        }
        let doc = document(&format!("<w:p>{a}{CITATION}</w:p>{BARE}"));
        assert!(!verify_implicit(&doc, &[CODE, CODE, "BIBLIOGRAPHY"]));
        assert!(!verify_implicit(&document(BARE), &["BIBLIOGRAPHY"]));
        for invalid in [
            BARE.replace("end\"", "begin\""),
            BARE.replace("separate\"", "end\""),
            BARE.replace("Birch", "<w:instrText>ignored</w:instrText>"),
            BARE.replace("Birch", "<w:fldChar w:fldCharType=\"begin\"/>"),
            BARE.replace("Birch", &a),
            BARE.replace("<w:i/>", "<w:fldSimple w:instr=\"PAGE\"/>"),
            BARE.replace("<w:i/>", "<w:delInstrText/>"),
            BARE.replace(
                "w:fldCharType=\"begin\"",
                "w:fldCharType=\"begin\" w:fldLock=\"1\"",
            ),
            LIST.replace("BIBLIOGRAPHY", "CITATION SCR1"),
            format!("<w:txbxContent>{BARE}</w:txbxContent>"),
        ] {
            let doc = document(&format!("<w:p>{a}</w:p>{invalid}"));
            assert!(!verify_implicit(&doc, &[CODE, "BIBLIOGRAPHY"]), "{invalid}");
        }
    }

    #[test]
    fn implicit_controls_refuse_bare_fields_and_non_native_wrappers() {
        let a = wrapper("-2", "citation", CITATION);
        assert!(verify_implicit(&document(&a), &[CODE]));
        for extra in [CITATION, LIST, "<w:r><w:instrText>PAGE</w:instrText></w:r>"] {
            assert!(!verify_implicit(&document(&format!("{extra}{a}")), &[CODE]));
            assert!(!verify_implicit(&document(&format!("{a}{extra}")), &[CODE]));
        }
        for marker in [
            "<w:text/>",
            "<w:citation/><w:dataBinding/>",
            "<w:citation/><w:lock/>",
        ] {
            assert!(!verify_implicit(
                &document(&a.replace("<w:citation/>", marker)),
                &[CODE]
            ));
        }
        assert!(!verify_implicit(
            &document(&wrapper("5", "citation", &a)),
            &[CODE]
        ));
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
        assert!(verify_implicit(
            &package(&format!("{ignored}{part}")),
            &[CODE, "BIBLIOGRAPHY"]
        ));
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
