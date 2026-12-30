//! Bounded ZIP and OPC handling. No package paths are extracted to disk.
use crate::{Document, Error, Result, odt};
use roxmltree::{Document as Xml, ParsingOptions};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    fs::File,
    io::{Cursor, Read, Seek, Write},
    path::Path,
    sync::Arc,
};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

pub(super) type Parts = BTreeMap<String, Arc<[u8]>>;
pub(super) const DOC: &str = "word/document.xml";
pub(super) const RELS: &str = "word/_rels/document.xml.rels";
pub(super) const TYPES: &str = "[Content_Types].xml";
pub(super) const REL_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
pub(super) const OFFICE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/";
pub(super) const CONTENT: &str = "http://schemas.openxmlformats.org/package/2006/content-types";
const MIB: usize = 1024 * 1024;
const TOTAL: usize = 160 * MIB;
const MAX_FILE: usize = 64 * MIB;
pub(super) const MAX_XML: usize = 16 * MIB;

// OPC part names compare ASCII case-insensitively. Scan and mask the same
// parts even when the archive uses noncanonical casing for a secondary story.
pub(super) fn word_xml(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.starts_with("word/") && lower.ends_with(".xml")
}

fn filename(path: &Path) -> bool {
    path.extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("docx"))
}

fn bounded(path: &Path) -> Result<std::io::Take<File>> {
    let meta = path.symlink_metadata().map_err(|_| Error::Io)?;
    if !meta.is_file() || !(filename(path) || odt::filename(path)) {
        return Err(Error::Invalid);
    }
    if meta.len() > MAX_FILE as u64 {
        return Err(Error::TooLarge);
    }
    File::open(path)
        .map(|file| file.take(MAX_FILE as u64 + 1))
        .map_err(|_| Error::Io)
}

fn bytes(path: &Path) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    bounded(path)?
        .read_to_end(&mut bytes)
        .map_err(|_| Error::Io)?;
    if bytes.len() > MAX_FILE {
        return Err(Error::TooLarge);
    }
    Ok(bytes)
}

// Automatic idle checks need only the digest, never the complete ZIP in RAM.
pub(super) fn check_current(path: &Path, expected: [u8; 32]) -> Result<()> {
    let mut file = bounded(path)?;
    let mut block = [0u8; 16 * 1024];
    let mut hash = Sha256::new();
    loop {
        let n = file.read(&mut block).map_err(|_| Error::Io)?;
        if n == 0 {
            break;
        }
        if file.limit() == 0 {
            return Err(Error::TooLarge);
        }
        hash.update(&block[..n]);
    }
    if <[u8; 32]>::from(hash.finalize()) != expected {
        return Err(Error::Changed);
    }
    Ok(())
}

pub(super) fn checked_bytes(path: &Path, expected: [u8; 32]) -> Result<Vec<u8>> {
    let data = bytes(path)?;
    if <[u8; 32]>::from(Sha256::digest(&data)) != expected {
        return Err(Error::Changed);
    }
    Ok(data)
}

pub(super) fn text<'a>(parts: &'a Parts, path: &str) -> Result<&'a str> {
    let data = parts.get(path).ok_or(Error::Invalid)?;
    std::str::from_utf8(data).map_err(|_| Error::Unsupported)
}

pub(super) fn parse(xml: &str) -> Result<Xml<'_>> {
    if xml.len() > MAX_XML {
        return Err(Error::TooLarge);
    }
    let options = ParsingOptions {
        nodes_limit: 300_000,
        allow_dtd: false,
        ..Default::default()
    };
    Xml::parse_with_options(xml, options).map_err(|_| Error::Invalid)
}

pub(super) fn replace(parts: &mut Parts, name: &str, data: String) -> Result<()> {
    parse(&data)?;
    parts.insert(name.to_owned(), Arc::from(data.into_bytes()));
    Ok(())
}

pub(super) fn open(path: &Path, syntax: &crate::draft::Syntax) -> Result<(Parts, [u8; 32])> {
    let input = bytes(path)?;
    let hash = Sha256::digest(&input).into();
    let parts = if odt::filename(path) {
        odt::unpack(&input, syntax)?
    } else {
        unpack(&input)?
    };
    Ok((parts, hash))
}

pub(super) fn archive(input: &[u8]) -> Result<Parts> {
    let mut zip = ZipArchive::new(Cursor::new(input)).map_err(|_| Error::Invalid)?;
    if zip.len() > 2048 {
        return Err(Error::TooLarge);
    }
    zip.validate_header_consistency()
        .map_err(|_| Error::Invalid)?;
    let mut parts = Parts::new();
    let mut names = HashSet::new();
    let mut budget = TOTAL;
    for i in 0..zip.len() {
        let file = zip.by_index(i).map_err(|_| Error::Invalid)?;
        let name = file.name().map_err(|_| Error::Invalid)?.into_owned();
        let lower = name.to_ascii_lowercase();
        if name.len() > 512
            || name.contains([':', '\\', '\0'])
            || file.encrypted()
            || file.is_symlink()
            || name
                .trim_end_matches('/')
                .split('/')
                .any(|s| matches!(s, "" | "." | ".."))
            || !names.insert(lower.clone())
        {
            return Err(Error::Invalid);
        }
        if file.is_dir() {
            continue;
        }
        if lower.starts_with("_xmlsignatures/")
            || lower.starts_with("word/activex/")
            || lower.contains("vbaproject")
            || lower.starts_with("word/embeddings/")
        {
            return Err(Error::Unsupported);
        }
        let xml = lower.ends_with(".xml") || lower.ends_with(".rels");
        let max = budget.min(if xml { MAX_XML } else { MAX_FILE });
        let size = file.size();
        if size > max as u64 {
            return Err(Error::TooLarge);
        }
        let mut data = Vec::new();
        file.take(size + 1)
            .read_to_end(&mut data)
            .map_err(|_| Error::Invalid)?;
        if data.len() as u64 != size {
            return Err(Error::Invalid);
        }
        if xml {
            let content = std::str::from_utf8(&data).map_err(|_| Error::Unsupported)?;
            let doc = parse(content)?;
            if lower.ends_with(".rels") {
                validate_rels(&doc)?;
            }
        }
        budget -= data.len();
        parts.insert(name, Arc::from(data));
    }
    Ok(parts)
}

pub(super) fn unpack(input: &[u8]) -> Result<Parts> {
    let parts = archive(input)?;
    let types = parse(text(&parts, TYPES)?)?;
    if !types.root_element().has_tag_name((CONTENT, "Types")) {
        return Err(Error::Invalid);
    }
    let mut main = 0;
    let mut names = HashSet::new();
    let mut defaults = HashSet::new();
    for node in types.root_element().children().filter(|n| n.is_element()) {
        let ty = node.attribute("ContentType").ok_or(Error::Invalid)?;
        if node.has_tag_name((CONTENT, "Override")) {
            let path = node
                .attribute("PartName")
                .and_then(|s| s.strip_prefix('/'))
                .ok_or(Error::Invalid)?;
            if !names.insert(path.to_ascii_lowercase()) || !parts.contains_key(path) {
                return Err(Error::Invalid);
            }
        } else if node.has_tag_name((CONTENT, "Default")) {
            let ext = node
                .attribute("Extension")
                .ok_or(Error::Invalid)?
                .to_ascii_lowercase();
            if !defaults.insert(ext) {
                return Err(Error::Invalid);
            }
        } else {
            return Err(Error::Invalid);
        }
        if ty.to_ascii_lowercase().contains("macroenabled") {
            return Err(Error::Unsupported);
        }
        if node.attribute("PartName") == Some("/word/document.xml") {
            if ty
                != "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"
            {
                return Err(Error::Unsupported);
            }
            main += 1;
        }
    }
    let rels = parse(text(&parts, "_rels/.rels")?)?;
    let docs = rels
        .root_element()
        .children()
        .filter(|n| n.attribute("Type") == Some(&format!("{OFFICE}officeDocument")))
        .filter_map(|n| n.attribute("Target"))
        .collect::<Vec<_>>();
    if !defaults.contains("xml")
        || !defaults.contains("rels")
        || !parts.contains_key(DOC)
        || main != 1
        || docs.len() != 1
        || docs[0].trim_start_matches('/') != DOC
    {
        return Err(Error::Invalid);
    }
    Ok(parts)
}

fn validate_rels(doc: &Xml<'_>) -> Result<()> {
    if !doc.root_element().has_tag_name((REL_NS, "Relationships")) {
        return Err(Error::Invalid);
    }
    let mut ids = HashSet::new();
    for node in doc.root_element().children().filter(|n| n.is_element()) {
        let id = node.attribute("Id").ok_or(Error::Invalid)?;
        let ty = node.attribute("Type").ok_or(Error::Invalid)?;
        let target = node.attribute("Target").ok_or(Error::Invalid)?;
        if !node.has_tag_name((REL_NS, "Relationship"))
            || id.is_empty()
            || target.is_empty()
            || !ids.insert(id)
        {
            return Err(Error::Invalid);
        }
        if node
            .attribute("TargetMode")
            .is_some_and(|s| s != "Internal")
            && ty != format!("{OFFICE}hyperlink")
        {
            return Err(Error::Unsupported);
        }
    }
    Ok(())
}

pub(super) fn publish(doc: &Document, target: &Path, parts: &Parts) -> Result<()> {
    let correct_type = if doc.is_odt() {
        odt::filename(target)
    } else {
        filename(target)
    };
    if !correct_type || target.try_exists().map_err(|_| Error::Io)? {
        return Err(Error::Destination);
    }
    let parent = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let temp = tempfile::NamedTempFile::new_in(parent).map_err(|_| Error::Io)?;
    let temp = encode(temp, parts)?;
    temp.as_file().sync_all().map_err(|_| Error::Io)?;
    doc.check_publication()?;
    temp.persist_noclobber(target)
        .map_err(|_| Error::Destination)?;
    Ok(())
}

pub(super) fn encode<W: Write + Seek>(writer: W, parts: &Parts) -> Result<W> {
    if parts.len() > 2048 || parts.values().map(|p| p.len()).sum::<usize>() > TOTAL {
        return Err(Error::TooLarge);
    }
    let mut zip = ZipWriter::new(writer);
    // ODF 1.3 Part 2: place the uncompressed MIME declaration first, with
    // no extra field. A DOCX might also have an unrelated part of this name.
    let odt = !parts.contains_key(TYPES) && parts.contains_key("mimetype");
    if odt {
        zip.start_file(
            "mimetype",
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored),
        )
        .map_err(|_| Error::Io)?;
        zip.write_all(&parts["mimetype"]).map_err(|_| Error::Io)?;
    }
    for (path, content) in parts {
        if odt && path == "mimetype" {
            continue;
        }
        zip.start_file(path, SimpleFileOptions::default())
            .map_err(|_| Error::Io)?;
        zip.write_all(content).map_err(|_| Error::Io)?;
    }
    let mut writer = zip.finish().map_err(|_| Error::Io)?;
    if writer.stream_position().map_err(|_| Error::Io)? > MAX_FILE as u64 {
        return Err(Error::TooLarge);
    }
    Ok(writer)
}

impl Document {
    /// Revalidate the source and project immediately before publishing any
    /// derived output, including a potentially slow PDF conversion.
    pub fn check_publication(&self) -> Result<()> {
        self.check_current()?;
        if self.publish_guard.as_ref().is_some_and(|check| !check()) {
            return Err(Error::Changed);
        }
        Ok(())
    }

    /// Refuse to export any reviewed data after the file on disk changed.
    pub fn check_current(&self) -> Result<()> {
        check_current(&self.path, self.digest)
    }
}
