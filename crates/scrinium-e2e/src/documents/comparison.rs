//! Compare the same DOCX package after each independent engine has saved it.
use super::{
    BTreeMap, Document, MAIN, Path, REL, Result, W, fs,
    manuscripts::{native_variant, parts, word},
};
use crate::environment::{Owned, Profile};
use std::{
    io::{Cursor, Read, Seek, Write},
    time::Duration,
};
use zip::{ZipWriter, write::SimpleFileOptions};

const BIB: &str = "http://schemas.openxmlformats.org/officeDocument/2006/bibliography";
const IMAGE: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGNgcOsGAAEbANJm+FQtAAAAAElFTkSuQmCC";
const DRAWING: &str = r#"<w:p><w:r><w:drawing
xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"
xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"
xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"
xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
<wp:inline><wp:extent cx="914400" cy="914400"/>
<wp:docPr id="1" name="Image"/><a:graphic>
<a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture">
<pic:pic><pic:nvPicPr><pic:cNvPr id="1" name="Image"/>
<pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="rId2"/>
<a:stretch><a:fillRect/></a:stretch></pic:blipFill>
<pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="914400" cy="914400"/></a:xfrm>
<a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic>
</a:graphicData></a:graphic></wp:inline>
</w:drawing></w:r></w:p>"#;
type Entries = BTreeMap<String, Vec<u8>>;

fn fixture(count: usize) -> Result<Vec<u8>> {
    let mut files = parts(&native_variant(
        "Cloud atlas",
        Some(r"CITATION SCR1 \m SCR2 \l 1033"),
    )?)?;
    let mut edit = |name: &str, from: &str, to: &str| -> Result {
        let bytes = files.get_mut(name).ok_or("Missing input part")?;
        let text = std::str::from_utf8(bytes)?;
        if !text.contains(from) {
            return Err(format!("Missing insertion point in {name}").into());
        }
        *bytes = text.replacen(from, to, 1).into_bytes();
        Ok(())
    };
    let paragraphs = concat!(
        "<w:p><w:r><w:t>\u{7814}\u{7a76} &amp; Research [@Ao</w:t></w:r>",
        "<w:r><w:rPr><w:i/></w:rPr><w:t>ki2024]</w:t></w:r></w:p>"
    )
    .repeat(count);
    edit(MAIN, "<w:body>", &format!("<w:body>{paragraphs}{DRAWING}"))?;
    edit(
        "word/_rels/document.xml.rels",
        "</Relationships>",
        &format!(
            r#"<Relationship Id="rId2" Type="{REL}image" Target="media/image1.png"/></Relationships>"#
        ),
    )?;
    edit(
        "[Content_Types].xml",
        "</Types>",
        r#"<Default Extension="png" ContentType="image/png"/></Types>"#,
    )?;
    files.insert(
        "word/media/image1.png".into(),
        data_encoding::BASE64.decode(IMAGE.as_bytes())?,
    );
    let mut archive = ZipWriter::new(Cursor::new(vec![]));
    for (name, data) in files {
        archive.start_file(
            name,
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated),
        )?;
        archive.write_all(&data)?;
    }
    Ok(archive.finish()?.into_inner())
}

struct Scan {
    markers: Vec<(String, String)>,
    titles: Vec<(String, String)>,
    paragraphs: Vec<String>,
    instructions: Vec<String>,
    images: Vec<Vec<u8>>,
    drawings: usize,
}

impl Scan {
    fn differences(&self, other: &Self) -> Vec<&'static str> {
        [
            ("markers", self.markers != other.markers),
            ("titles", self.titles != other.titles),
            ("paragraphs", self.paragraphs != other.paragraphs),
            ("instructions", self.instructions != other.instructions),
            ("images", self.images != other.images),
            ("drawings", self.drawings != other.drawings),
        ]
        .into_iter()
        .filter_map(|(key, changed)| changed.then_some(key))
        .collect()
    }
}

fn scan(files: &Entries) -> Result<Scan> {
    let xml = std::str::from_utf8(files.get(MAIN).ok_or("Missing document part")?)?;
    let fields = word(xml)?;
    let mut result = Scan {
        markers: vec![],
        titles: vec![],
        images: vec![],
        paragraphs: fields.lines,
        instructions: fields
            .instructions
            .iter()
            .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
            .collect(),
        drawings: Document::parse(xml)?
            .descendants()
            .filter(|n| n.has_tag_name((W, "drawing")))
            .count(),
    };
    for (name, bytes) in files {
        if name.starts_with("word/media/") {
            result.images.push(bytes.clone())
        }
        if !name.starts_with("customXml/") || !name.ends_with(".xml") {
            continue;
        }
        let doc = Document::parse(std::str::from_utf8(bytes)?)?;
        for item in doc
            .descendants()
            .filter(|n| n.has_tag_name((BIB, "Source")))
        {
            let field = |key| {
                item.children()
                    .find(|n| n.has_tag_name((BIB, key)))
                    .and_then(|n| n.text())
                    .unwrap_or_default()
                    .to_owned()
            };
            let tag = field("Tag");
            result.titles.push((tag.clone(), field("Title")));
            for n in item
                .children()
                .filter(|n| n.has_tag_name((BIB, "Comments")))
            {
                result
                    .markers
                    .push((tag.clone(), n.text().unwrap_or_default().to_owned()));
            }
        }
    }
    result.markers.sort();
    result.titles.sort();
    result.images.sort();
    Ok(result)
}

fn run_engine(
    profile: &Profile,
    binary: &Path,
    input: &Path,
    output: &Path,
    verify: bool,
) -> Result<(bool, String)> {
    let mut log = tempfile::tempfile_in(profile.root())?;
    let mut command = profile.command(binary);
    command.arg(input).arg(output);
    if verify {
        command
            .stderr(log.try_clone()?)
            .stdout(std::process::Stdio::null());
    } else {
        command.stdout(log.try_clone()?);
    }
    let status = Owned::spawn(&mut command)?.wait(Duration::from_secs(120))?;
    if status.code().is_none() || (!verify && !status.success()) {
        return Err(format!("Failed DOCX round trip: {} {status}", binary.display()).into());
    }
    log.rewind()?;
    let mut text = String::new();
    log.take(64 * 1024).read_to_string(&mut text)?;
    Ok((status.success(), text.trim().to_owned()))
}

pub(super) fn run(directory: &Path) -> Result {
    let program = |name: &str| directory.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    for count in [1, 1000] {
        let profile = Profile::new()?;
        let path = profile.root().join("example.docx");
        let data = fixture(count)?;
        fs::write(&path, &data)?;
        let input = parts(&data)?;
        let before = scan(&input)?;
        println!("Input {count} extra paragraphs, {} bytes", data.len());
        for engine in ["scrinium", "wordcraft"] {
            let binary = program(engine);
            let output = profile.root().join(format!("{engine}.docx"));
            let (_, peak) = run_engine(&profile, &binary, &path, &output, false)?;
            if fs::read(&path)? != data {
                return Err(format!("{engine} changed the original").into());
            }
            let result = parts(&fs::read(&output)?)?;
            let after = scan(&result)?;
            let changed = before.differences(&after);
            let intact = input
                .iter()
                .filter(|(k, v)| result.get(*k) == Some(*v))
                .count();
            let (ok, message) = run_engine(
                &profile,
                &program("scrinium"),
                &output,
                &output.with_extension("verify.docx"),
                true,
            )?;
            let status = if ok { "OK" } else { &message };
            println!(
                "{engine} exe={} B output={} B peak={peak} KiB identical parts={intact}/{} markers={} changed={changed:?} verify={status}",
                fs::metadata(binary)?.len(),
                fs::metadata(output)?.len(),
                input.len(),
                after.markers.len()
            );
            // The second engine is measured precisely because its differences are of interest.
            if engine == "scrinium" && (!changed.is_empty() || input != result || !ok) {
                return Err("Unexpected change in standard copy".into());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lost_markers_are_detected_despite_unchanged_display() -> Result {
        let original = fixture(1)?;
        let mut rebuilt = parts(&original)?;
        let before = scan(&rebuilt)?;
        assert_eq!(before.markers.len(), 2);
        assert_eq!(before.images.len(), 1);
        assert_eq!(before.instructions.len(), 5);
        assert_eq!(before.drawings, 1);
        assert_eq!(
            before.paragraphs[0],
            "\u{7814}\u{7a76} & Research [@Aoki2024]"
        );
        let item = rebuilt
            .get_mut("customXml/item1.xml")
            .ok_or("Missing bibliography")?;
        *item = std::str::from_utf8(item)?
            .replace("b:Comments", "b:Lost")
            .into_bytes();
        assert_eq!(before.differences(&scan(&rebuilt)?), ["markers"]);
        assert!(before.differences(&scan(&parts(&original)?)?).is_empty());
        Ok(())
    }

    #[test]
    fn edited_source_is_detected_even_when_binding_count_is_unchanged() -> Result {
        let original = fixture(1000)?;
        let mut rebuilt = parts(&original)?;
        let before = scan(&rebuilt)?;
        assert_eq!(
            before
                .paragraphs
                .iter()
                .filter(|s| s.contains("[@Aoki2024]"))
                .count(),
            1000
        );
        let item = rebuilt
            .get_mut("customXml/item1.xml")
            .ok_or("Missing bibliography")?;
        *item = std::str::from_utf8(item)?
            .replace("Cloud atlas", "Lost")
            .into_bytes();
        assert_eq!(before.differences(&scan(&rebuilt)?), ["titles"]);
        Ok(())
    }
}
