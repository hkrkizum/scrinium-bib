//! Independent checks for trial DOCX packages and real bibliography renders.
mod comparison;
mod custom;
mod legacy;
pub mod manuscripts;
mod quarto;
mod viewer;

use crate::environment::Result;
use roxmltree::Document;
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{Cursor, Read, Write},
    path::Path,
};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/";
const MAIN: &str = "word/document.xml";
const MIB: u64 = 1024 * 1024;
type Parts = BTreeMap<String, String>;

fn package(mut parts: Parts) -> Result<Vec<u8>> {
    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    if let Some(media) = parts.remove("mimetype") {
        archive.start_file(
            "mimetype",
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored),
        )?;
        archive.write_all(media.as_bytes())?;
    }
    for (name, data) in parts {
        archive.start_file(
            name,
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated),
        )?;
        archive.write_all(data.as_bytes())?;
    }
    Ok(archive.finish()?.into_inner())
}

struct Package<'a>(ZipArchive<Cursor<&'a [u8]>>);

impl<'a> Package<'a> {
    fn open(bytes: &'a [u8]) -> Result<Self> {
        let archive = ZipArchive::new(Cursor::new(bytes))?;
        if archive.has_duplicate_names() || archive.len() > 256 {
            return Err("Duplicate or excessive ZIP entries".into());
        }
        Ok(Self(archive))
    }

    fn xml(&mut self, name: &str, max: u64) -> Result<String> {
        let part = self.0.by_name(name)?;
        if part.size() > max {
            return Err(format!("Oversized XML part {name}").into());
        }
        let mut data = String::new();
        part.take(max + 1).read_to_string(&mut data)?;
        if data.len() as u64 > max || data.contains('\0') || data.contains("<!DOCTYPE") {
            return Err(format!("Invalid XML, size or DTD in {name}").into());
        }
        Ok(data)
    }
}

fn one<T>(items: impl IntoIterator<Item = T>, label: &str) -> Result<T> {
    let mut items = items.into_iter();
    let item = items.next().ok_or_else(|| format!("Missing {label}"))?;
    if items.next().is_some() {
        return Err(format!("Duplicate {label}").into());
    }
    Ok(item)
}

fn trial(path: &Path) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    File::open(path)?
        .take(16 * MIB + 1)
        .read_to_end(&mut data)?;
    if data.len() as u64 > 16 * MIB {
        return Err("Oversized trial document".into());
    }
    Ok(data)
}

/// Run one explicit non-GUI check. The first argument identifies the check.
pub fn run(args: &[String]) -> Result {
    let [command, file, rest @ ..] = args else {
        return Err("Expected document command and path".into());
    };
    let path = Path::new(file);
    match (command.as_str(), rest) {
        ("check-legacy", []) => {
            let report = legacy::inspect(&trial(path)?)?;
            println!("{report}");
            if report["status"] != "PASS" {
                return Err("Legacy field check failed".into());
            }
        }
        ("write-ooxml", []) => {
            let data = package(custom::fixture())?;
            custom::check(&data)?;
            File::create_new(path)?.write_all(&data)?;
            custom::check(&fs::read(path)?)?;
        }
        ("check-ooxml", []) => custom::check(&trial(path)?)?,
        ("docx-compare", []) => return comparison::run(&path.canonicalize()?),
        ("pdf-viewer", [folder]) => return viewer::run(&path.canonicalize()?, Path::new(folder)),
        ("quarto", _) => return quarto::run(path, rest),
        ("odt-worker", []) => return manuscripts::check_odt_worker(&path.canonicalize()?),
        ("native-docx", []) => {
            return manuscripts::exercise_documents(
                &path.canonicalize()?,
                crate::environment::Profile::new()?.root(),
            );
        }
        ("publish-docx" | "publish-odt", []) => {
            return manuscripts::trial(&path.canonicalize()?, command.ends_with("odt"), None);
        }
        ("writer-docx" | "writer-odt", []) => {
            return manuscripts::trial(
                &path.canonicalize()?,
                command.ends_with("odt"),
                Some("soffice"),
            );
        }
        ("writer-docx" | "writer-odt", [office]) => {
            return manuscripts::trial(
                &path.canonicalize()?,
                command.ends_with("odt"),
                Some(office),
            );
        }
        _ => return Err("Unexpected document command or arguments".into()),
    }
    Ok(())
}
