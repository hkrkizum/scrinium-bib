//! Independent checks of the files produced by the application and by Writer.
#[path = "inputs.rs"]
mod inputs;
#[path = "protocol.rs"]
mod protocol;
pub(super) use self::inputs::native_variant;
pub use self::inputs::{draft, native, odt, pad_zip, revision};
use self::protocol::verify_pdf;
pub(crate) use self::protocol::worker;
pub use self::protocol::{check_odt_worker, frame, reply};
#[cfg(test)]
use self::protocol::{odt_page, pdf_text};
use super::{Document, MAIN, MIB, Package, Result, W, fs};
use crate::environment::{Owned, Profile};
#[cfg(test)]
use serde_json::json;
use std::{collections::BTreeMap, io::Read, path::Path, time::Duration};
const ODF: &str = "urn:oasis:names:tc:opendocument:xmlns:";
const MANIFEST: &str = "META-INF/manifest.xml";
const HEADER: &str = "\u{539f}\u{7a3f} & form [@somthing-comment]";
const TITLES: [&str; 2] = ["Alpha sample", "Beta sample"];

pub(super) struct Fields {
    pub(super) lines: Vec<String>,
    pub(super) instructions: Vec<String>,
    locks: Vec<bool>,
    field_count: usize,
}

pub(super) fn word(xml: &str) -> Result<Fields> {
    let doc = Document::parse(xml)?;
    let elements = |name| doc.descendants().filter(move |n| n.has_tag_name((W, name)));
    let lines = elements("p")
        .map(|p| {
            p.descendants()
                .filter(|n| n.has_tag_name((W, "t")))
                .filter_map(|n| n.text())
                .collect()
        })
        .collect();
    let instructions = elements("instrText")
        .map(|n| n.text().unwrap_or_default().to_owned())
        .collect();
    let locks = elements("fldChar")
        .filter(|n| n.attribute((W, "fldCharType")) == Some("begin"))
        .map(|n| matches!(n.attribute((W, "fldLock")), Some("1" | "true" | "on")))
        .collect();
    Ok(Fields {
        lines,
        instructions,
        locks,
        field_count: elements("fldChar").count(),
    })
}

fn odt_lines(xml: &str) -> Result<Vec<String>> {
    let doc = Document::parse(xml)?;
    let ns = format!("{ODF}text:1.0");
    Ok(doc
        .descendants()
        .filter(|n| n.has_tag_name((ns.as_str(), "p")))
        .map(|p| {
            p.descendants()
                .filter(|n| n.is_text())
                .filter_map(|n| n.text())
                .collect()
        })
        .collect())
}

pub(super) fn parts(data: &[u8]) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut archive = Package::open(data)?;
    let mut result = BTreeMap::new();
    let mut remaining = 32 * MIB;
    for index in 0..archive.0.len() {
        let entry = archive.0.by_index(index)?;
        if entry.is_dir() {
            continue;
        }
        let key = entry.name()?.into_owned();
        let mut value = vec![];
        entry.take(remaining + 1).read_to_end(&mut value)?;
        remaining = remaining
            .checked_sub(value.len() as u64)
            .ok_or("Unexpectedly large output package")?;
        result.insert(key, value);
    }
    Ok(result)
}

fn bindings(data: &[u8]) -> Result<usize> {
    Ok(parts(data)?
        .values()
        .map(|part| String::from_utf8_lossy(part).matches("Scrinium:1:").count())
        .sum())
}

fn submission(data: &[u8], expected: &[String]) -> Result {
    let fields = word(&Package::open(data)?.xml(MAIN, 4 * MIB)?)?;
    if fields.lines != expected
        || fields.field_count > 0
        || !fields.instructions.is_empty()
        || bindings(data)? != 0
    {
        return Err("Submission lost visible text or leaked source bindings".into());
    }
    Ok(())
}

fn digits(text: &str) -> Vec<&str> {
    text.split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .collect()
}

fn check_native(before: &[u8], root: &Path, grouped: bool) -> Result {
    if parts(before)? != parts(&fs::read(root.join("word-standard.docx"))?)? {
        return Err("Standard copy changed DOCX parts".into());
    }
    let expected = word(&Package::open(before)?.xml(MAIN, MIB)?)?;
    let formatted = fs::read(root.join("csl.docx"))?;
    let fields = word(&Package::open(&formatted)?.xml(MAIN, 4 * MIB)?)?;
    if fields.instructions != expected.instructions
        || fields.locks != vec![true; 4 + usize::from(grouped)]
    {
        return Err("CSL lost instructions or field locks".into());
    }
    let [header, first, second, repeat, rest @ ..] = fields.lines.as_slice() else {
        return Err("Truncated native output".into());
    };
    if header != "Example manuscript"
        || digits(first) != ["1"]
        || digits(second) != ["2"]
        || first != repeat
    {
        return Err(format!("Wrong repeated citations: {:?}", fields.lines).into());
    }
    let rest = if grouped {
        let (group, tail) = rest.split_first().ok_or("Missing grouped citation")?;
        if digits(group) != ["1", "2"] {
            return Err("Incomplete grouped citation".into());
        }
        tail
    } else {
        rest
    };
    let bibliography = rest.join(" ").to_lowercase();
    let recovered = fs::read_to_string(root.join("recovered.bib"))?.to_lowercase();
    for title in ["cloud atlas", "rain atlas"] {
        if bibliography.matches(title).count() != 1 || recovered.matches(title).count() != 1 {
            return Err(format!("Expected one rendered and one recovered {title}").into());
        }
    }
    submission(&fs::read(root.join("submission.docx"))?, &fields.lines)
}

/// Invoke the debug exporter on two valid and two unsupported Word packages.
pub fn exercise_documents(binary: &Path, root: &Path) -> Result {
    let temp = tempfile::tempdir_in(root)?;
    let profile = Profile::new()?;
    for (kind, extra) in [
        ("native", None),
        ("grouped", Some(r"CITATION SCR1 \m SCR2 \l 1033")),
        ("cwyw", Some("ADDIN EN.CITE.DATA")),
        ("zotero", Some("ADDIN ZOTERO_ITEM CSL_CITATION")),
    ] {
        let path = temp.path().join(format!("{kind}.docx"));
        let output = temp.path().join(kind);
        fs::create_dir(&output)?;
        let before = native_variant("Cloud atlas", extra)?;
        fs::write(&path, &before)?;
        let status = Owned::spawn(
            profile
                .command(binary)
                .arg("--word-docx-check")
                .arg(&path)
                .arg(&output),
        )?
        .wait(Duration::from_secs(30))?;
        if before != fs::read(path)? {
            return Err(format!("{kind}: changed original").into());
        }
        if matches!(kind, "cwyw" | "zotero") {
            if status.success() || status.code().is_none() || fs::read_dir(output)?.next().is_some()
            {
                return Err(format!(
                    "{kind}: expected controlled rejection without output, got {status}"
                )
                .into());
            }
        } else {
            if !status.success() {
                return Err(format!("{kind}: {status}").into());
            }
            check_native(&before, &output, kind == "grouped")?;
        }
    }
    Ok(())
}

fn verify_lines(lines: &[String], strict: bool) -> Result {
    let [header, first, second, repeat, bib @ ..] = lines else {
        return Err("Missing citation paragraphs".into());
    };
    let valid = if strict {
        first == "First (1) end" && second == "Second (2)" && repeat == "Repeat (1)"
    } else {
        first.starts_with("First ")
            && first.ends_with(" end")
            && digits(first) == ["1"]
            && second.starts_with("Second ")
            && digits(second) == ["2"]
            && repeat.starts_with("Repeat ")
            && digits(repeat) == ["1"]
    };
    let bibliography = bib.join(" ");
    if header != HEADER || !valid || TITLES.iter().any(|s| bibliography.matches(s).count() != 1) {
        return Err(format!("Incorrect draft output: {lines:?}").into());
    }
    Ok(())
}

fn verify_word(root: &Path) -> Result {
    let mut expected = None;
    for name in ["word-standard", "csl"] {
        let data = fs::read(root.join(format!("{name}.docx")))?;
        let fields = word(&Package::open(&data)?.xml(MAIN, 4 * MIB)?)?;
        verify_lines(&fields.lines, false)?;
        if expected
            .as_ref()
            .is_some_and(|lines| lines != &fields.lines)
        {
            return Err("Word outputs disagree".into());
        }
        expected = Some(fields.lines);
        if fields
            .instructions
            .iter()
            .filter(|s| s.trim().starts_with("CITATION "))
            .count()
            != 3
            || fields
                .instructions
                .iter()
                .filter(|s| s.trim() == "BIBLIOGRAPHY")
                .count()
                != 1
            || fields.locks != vec![name == "csl"; 4]
            || bindings(&data)? != 2
        {
            return Err(format!("{name}: wrong fields, locks or bindings").into());
        }
    }
    submission(
        &fs::read(root.join("submission.docx"))?,
        &expected.ok_or("Missing standard copy")?,
    )
}

fn verify_odt(original: &[u8], output: &[u8]) -> Result {
    let mut copy = Package::open(output)?;
    {
        let item = copy.0.by_index(0)?;
        if item.name()? != "mimetype" || item.compression() != zip::CompressionMethod::Stored {
            return Err("Invalid ODF mimetype".into());
        }
    }
    let thumbnail = "Thumbnails/thumbnail.png";
    if copy.xml(MANIFEST, MIB)?.contains(thumbnail) {
        return Err("Stale thumbnail".into());
    }
    let mut expected = parts(original)?;
    expected.remove(thumbnail);
    let actual = parts(output)?;
    if expected.keys().ne(actual.keys())
        || expected.iter().any(|(name, bytes)| {
            !matches!(name.as_str(), MANIFEST | "content.xml") && actual.get(name) != Some(bytes)
        })
    {
        return Err("Unrelated ODT parts changed".into());
    }
    verify_lines(&odt_lines(&copy.xml("content.xml", 4 * MIB)?)?, true)
}

/// Publish in a dedicated fixture directory and inspect the original, all copies and PDF.
pub fn publish(binary: &Path, path: &Path) -> Result {
    let root = path.parent().ok_or("No draft directory")?;
    let odt = path.extension().is_some_and(|ext| ext == "odt");
    let profile = Profile::new()?;
    let before = fs::read(path)?;
    Owned::spawn(
        profile
            .command(binary)
            .arg("--word-docx-check")
            .arg(path)
            .arg(root)
            .arg("--draft")
            .env("SCRINIUM_CONFIG_DIR", root.join("config")),
    )?
    .close(Duration::from_secs(if odt { 90 } else { 45 }))?;
    if fs::read(path)? != before {
        return Err("Publication changed original".into());
    }
    for entry in fs::read_dir(root)? {
        let path = entry?.path();
        if path.file_stem().is_some_and(|s| s == "stale")
            || (odt && path.extension().is_some_and(|s| s == "docx"))
        {
            return Err(format!("Unexpected output: {}", path.display()).into());
        }
    }
    if odt {
        verify_odt(&before, &fs::read(root.join("formatted.odt"))?)?
    } else {
        verify_word(root)?
    }
    verify_pdf(&profile, binary, &fs::read(root.join("formatted.pdf"))?)
}

pub(super) fn trial(binary: &Path, is_odt: bool, office: Option<&str>) -> Result {
    let profile = Profile::new()?;
    let root = profile.root();
    let extension = if is_odt { "odt" } else { "docx" };
    let original = root.join(format!("original.{extension}"));
    let Some(program) = office else {
        fs::write(
            &original,
            if is_odt {
                odt("Alpha", "", None)?
            } else {
                draft("Alpha", "")?
            },
        )?;
        return publish(binary, &original);
    };
    let convert = |fmt: &str, inputs: &[&str]| -> Result {
        let mut cmd = profile.command(program);
        cmd.arg("--headless")
            .arg(format!(
                "-env:UserInstallation=file://{}",
                root.join("profile").display()
            ))
            .args(["--convert-to", fmt, "--outdir"])
            .arg(root)
            .args(inputs);
        Owned::spawn(&mut cmd)?.close(Duration::from_secs(60))
    };
    fs::write(
        root.join("original.txt"),
        format!(
            "\u{feff}{HEADER}\nFirst [[cite:Alpha]] end\nSecond [[cite:Beta]]\nRepeat [[cite:Alpha]]"
        ),
    )?;
    convert(extension, &["original.txt"])?;
    publish(binary, &original)?;
    let outputs = if is_odt {
        &["formatted.odt"][..]
    } else {
        let mut before = parts(&fs::read(&original)?)?;
        let mut after = parts(&fs::read(root.join("submission.docx"))?)?;
        before.remove(MAIN);
        after.remove(MAIN);
        if before != after {
            return Err("Submission changed unrelated parts".into());
        }
        &["csl.docx", "word-standard.docx", "submission.docx"][..]
    };
    convert("txt:Text (encoded):UTF8", outputs)?;
    for output in outputs {
        let text = fs::read_to_string(root.join(output).with_extension("txt"))?;
        let text = text.trim_start_matches('\u{feff}');
        if is_odt {
            verify_lines(&text.lines().map(String::from).collect::<Vec<_>>(), true)?;
        } else {
            let numbers = text
                .lines()
                .filter(|s| {
                    ["First ", "Second ", "Repeat "]
                        .iter()
                        .any(|p| s.starts_with(p))
                })
                .filter_map(|s| digits(s).first().copied())
                .collect::<Vec<_>>();
            if !text.starts_with(HEADER)
                || numbers != ["1", "2", "1"]
                || TITLES.iter().any(|title| text.matches(title).count() != 1)
            {
                return Err(format!("{output}: wrong saved Writer display").into());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "manuscript_tests.rs"]
mod tests;
