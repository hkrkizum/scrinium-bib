//! Synthetic DOCX and ODT packages for desktop and command-line trials.
use crate::documents::{Package, Parts, Result, custom, package};
pub(super) const ODF: &str = "urn:oasis:names:tc:opendocument:xmlns:";
pub(super) const MANIFEST: &str = "META-INF/manifest.xml";
pub(super) const HEADER: &str = "\u{539f}\u{7a3f} & form [@somthing-comment]";
pub(super) const TITLES: [&str; 2] = ["Alpha sample", "Beta sample"];

use sha2::{Digest, Sha256};
const BIB: &str = "http://schemas.openxmlformats.org/officeDocument/2006/bibliography";
fn source(n: usize, title: &str) -> String {
    let fields = [
        ("JournalName", "Example reports"),
        ("SourceType", "JournalArticle"),
        ("Title", title),
        ("Year", "2024"),
    ];
    let mut digest = Sha256::new();
    for value in fields
        .iter()
        .flat_map(|&(k, v)| [k, v])
        .chain(["", "River", "Ana"])
    {
        digest.update((value.len() as u64).to_le_bytes());
        digest.update(value.as_bytes());
    }
    let hash = data_encoding::HEXLOWER.encode(&digest.finalize());
    let details = fields
        .iter()
        .map(|(k, v)| format!("<b:{k}>{}</b:{k}>", quick_xml::escape::escape(*v)))
        .collect::<String>();
    format!(
        r#"<b:Source><b:Tag>SCR{n}</b:Tag>{details}
<b:Author><b:Author><b:NameList><b:Person><b:Last>River</b:Last><b:First>Ana</b:First>
</b:Person></b:NameList></b:Author></b:Author>
<b:Comments>Scrinium:1:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa:{n}:{hash}:SCR{n}:</b:Comments></b:Source>"#
    )
}

pub(in crate::documents) fn native_variant(title: &str, extra: Option<&str>) -> Result<Vec<u8>> {
    let mut body = "<w:p><w:r><w:t>Example manuscript</w:t></w:r></w:p>".to_owned();
    for code in [
        r"CITATION SCR1 \l 1033",
        r"CITATION SCR2 \l 1033",
        r"CITATION SCR1 \l 1033",
    ]
    .into_iter()
    .chain(extra)
    .chain(["BIBLIOGRAPHY"])
    {
        body.push_str(&format!(
            r#"<w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r>
<w:r><w:instrText xml:space="preserve"> {code} </w:instrText></w:r>
<w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>Old result</w:t></w:r>
<w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>"#
        ));
    }
    let data = format!(
        r#"<b:Sources xmlns:b="{BIB}">{}{}</b:Sources>"#,
        source(1, title),
        source(2, "Rain atlas")
    );
    let props = format!(
        r#"<ds:datastoreItem xmlns:ds="http://schemas.openxmlformats.org/officeDocument/2006/customXml" ds:itemID="{{6C0C9D5F-BFA2-45C4-AF9C-52114DA3FE96}}">
<ds:schemaRefs><ds:schemaRef ds:uri="{BIB}"/></ds:schemaRefs></ds:datastoreItem>"#
    );
    package(custom::word_parts(&body, Some((data, props))))
}

/// A Word document with two distinct works and three citation sites.
pub fn native(title: &str) -> Result<Vec<u8>> {
    native_variant(title, None)
}

/// Split the first marker across two Word runs. Extra XML is test-owned.
pub fn draft(last: &str, extra: &str) -> Result<Vec<u8>> {
    word_draft("Beta", last, extra)
}

/// Generate a saved revision with the second key removed for search tests.
pub fn revision(extra: &str) -> Result<Vec<u8>> {
    word_draft("Alpha", "Alpha", extra)
}

fn word_draft(second: &str, last: &str, extra: &str) -> Result<Vec<u8>> {
    let body = format!(
        r#"<w:p><w:r><w:t>&#21407;&#31295; &amp; form [@somthing-comment]</w:t></w:r></w:p>
<w:p><w:r><w:t>First [[cite:Al</w:t></w:r>
<w:r><w:rPr><w:i/></w:rPr><w:t>pha]] end</w:t></w:r></w:p>
<w:p><w:r><w:t>Second [[cite:{second}]]</w:t></w:r></w:p>
<w:p><w:r><w:t>Repeat [[cite:{last}]]</w:t></w:r></w:p>{extra}"#
    );
    package(custom::word_parts(&body, None))
}

/// Match a previous file size using only an empty ZIP comment's padding.
pub fn pad_zip(original: &[u8], size: usize) -> Result<Vec<u8>> {
    let extra = size
        .checked_sub(original.len())
        .ok_or("Expected a shorter revision")?;
    let count = u16::try_from(extra)?;
    let mut data = original.to_vec();
    let start = data.len().checked_sub(22).ok_or("Truncated archive")?;
    if !data[start..].starts_with(b"PK\x05\x06") || !data.ends_with(&[0, 0]) {
        return Err("Expected an ordinary ZIP with an empty comment".into());
    }
    data[start + 20..].copy_from_slice(&count.to_le_bytes());
    data.resize(size, b' ');
    Package::open(&data)?;
    Ok(data)
}

/// Create a native ODT draft with an italic span splitting the first marker.
pub fn odt(last: &str, extra: &str, styles: Option<&str>) -> Result<Vec<u8>> {
    let media = "application/vnd.oasis.opendocument.text";
    let content = format!(
        r#"<office:document-content xmlns:office="{ODF}office:1.0"
 xmlns:text="{ODF}text:1.0" xmlns:style="{ODF}style:1.0"
 xmlns:fo="{ODF}xsl-fo-compatible:1.0" office:version="1.3">
 <office:automatic-styles><style:style style:family="text" style:name="T1">
 <style:text-properties fo:font-style="italic"/></style:style>
 <style:style style:name="Next" style:family="paragraph">
 <style:paragraph-properties fo:break-before="page"/></style:style></office:automatic-styles>
 <office:body><office:text>
 <text:p>&#21407;&#31295; &amp; form [@somthing-comment]</text:p>
 <text:p>First [[cite:Al<text:span text:style-name="T1">pha]]</text:span> end</text:p>
 <text:p>Second [[cite:Beta]]</text:p>
 <text:p>Repeat [[cite:{last}]]</text:p>{extra}
 </office:text></office:body></office:document-content>"#
    );
    let mut parts = Parts::from([
        ("mimetype".into(), media.into()),
        ("content.xml".into(), content),
    ]);
    if let Some(xml) = styles {
        parts.insert("styles.xml".into(), xml.into());
    }
    let entries=parts.keys().filter(|s|s.ends_with(".xml")).map(|name|format!(r#"<manifest:file-entry manifest:full-path="{name}" manifest:media-type="text/xml"/>"#)).collect::<String>();
    parts.insert(MANIFEST.into(),format!(r#"<manifest:manifest xmlns:manifest="{ODF}manifest:1.0" manifest:version="1.3"><manifest:file-entry manifest:full-path="/" manifest:media-type="{media}"/>{entries}</manifest:manifest>"#));
    package(parts)
}
