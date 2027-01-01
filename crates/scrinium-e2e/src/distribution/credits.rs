//! Compare the packaged catalog with the actual license and style inputs.
use super::{Path, Result, fs};
use roxmltree::Document;
use serde_json::Value;
use std::collections::BTreeMap;

fn require(text: &str, items: &[&str]) -> Result {
    for s in items {
        if !text.contains(s) {
            return Err(format!("Missing attribution {s}").into());
        }
    }
    Ok(())
}

fn read(path: &Path) -> Result<String> {
    Ok(fs::read_to_string(path)?.replace("\r\n", "\n"))
}

pub(super) fn attribution(root: &Path) -> Result {
    let text = read(&root.join("NOTICE.txt"))?;
    require(
        &text,
        &[
            "https://citationstyles.org/",
            "https://github.com/citation-style-language/styles",
            "https://github.com/citation-style-language/locales",
            "https://creativecommons.org/licenses/by-sa/3.0/",
            "CC BY-SA 3.0",
            "hayagriva-0.10.1 - MIT",
            "citationberg-0.7.0 - MIT",
            "clipboard-win 5.5.0",
            "error-code 3.4.0",
            "Boost Software License - Version 1.0",
        ],
    )?;
    let (mut styles, mut locales) = (0, 0);
    for entry in fs::read_dir(root)? {
        let path = entry?.path();
        let name = path
            .file_name()
            .and_then(|v| v.to_str())
            .ok_or("Invalid style name")?;
        if name.ends_with(".csl") {
            styles += 1
        } else if name.starts_with("locales-") && name.ends_with(".xml") {
            locales += 1
        } else {
            continue;
        }
        let xml = read(&path)?;
        let doc = Document::parse(&xml)?;
        let mut credit = name.to_owned();
        for role in ["author", "contributor", "translator"] {
            let roles = doc
                .root_element()
                .children()
                .filter(|s| s.tag_name().name() == "info")
                .flat_map(|s| s.children())
                .filter(|n| n.tag_name().name() == role);
            for n in roles
                .flat_map(|s| s.children())
                .filter(|n| n.tag_name().name() == "name")
            {
                let author = n.text().ok_or("Empty credit")?;
                credit.push_str(&format!("\n  {role}: {author}"));
            }
        }
        if !text.split("\n\n").any(|section| section == credit) {
            return Err(format!("Incomplete credits for {name}").into());
        }
    }
    if (styles, locales) != (7, 3) {
        return Err(format!("Unexpected style or locale count: {styles}, {locales}").into());
    }
    Ok(())
}

pub(super) fn catalog(entries: &Value) -> Result<BTreeMap<&str, &str>> {
    let mut result = BTreeMap::new();
    for entry in entries.as_array().ok_or("Invalid notice list")? {
        let title = entry["title"].as_str().ok_or("Missing license title")?;
        let text = entry["text"].as_str().ok_or("Missing notice")?;
        if title.trim().is_empty() || text.trim().is_empty() || result.insert(title, text).is_some()
        {
            return Err(format!("Empty or duplicate license {title}").into());
        }
    }
    Ok(result)
}

pub(super) fn installed(source: &Path, bytes: &[u8]) -> Result {
    let entries: Value = serde_json::from_slice(bytes)?;
    let published = catalog(&entries)?;
    let mut bundled = vec![
        ("Scrinium Bib", "LICENSE"),
        (
            "CSL - styles and locales",
            "crates/reference-citation/assets/NOTICE.txt",
        ),
    ];
    if cfg!(target_os = "linux") {
        bundled.extend([
            (
                "libxkbcommon 1.7.0 / libxkbcommon-x11",
                "third_party/licenses/libxkbcommon.txt",
            ),
            ("libxcb / libxcb-xkb", "third_party/licenses/libxcb.txt"),
            (
                "xcb-proto - xproto and xkb",
                "third_party/licenses/xcb-proto.txt",
            ),
        ]);
    }
    for (title, path) in bundled {
        if published.get(title).copied() != Some(read(&source.join(path))?.as_str()) {
            return Err(format!("Missing or changed notice: {title}").into());
        }
    }
    let includes = |prefix: &str| published.keys().any(|k| k.starts_with(prefix));
    if !includes("gpui ")
        || !includes("hayro ")
        || !includes("libsqlite3-sys ")
        || includes("clipboard-win ") != cfg!(windows)
        || includes("pdfium-render ")
    {
        return Err("Mismatched platform or missing linked library notices".into());
    }
    require(
        published
            .get("option-ext 0.2.0 - MPL-2.0")
            .ok_or("Missing MPL notice")?,
        &[
            "Mozilla Public License",
            "https://crates.io/api/v1/crates/option-ext/0.2.0/download",
            "pub trait OptionExt<T>",
            "impl<T> OptionExt<T> for Option<T>",
        ],
    )?;
    for (prefix, credit) in [
        ("hayro ", "Copyright (c) The Hayro Authors"),
        ("hayro-font ", "Foxit Software Inc."),
        ("hayro-font ", "Copyright 2014 PDFium Authors."),
        ("hayro-cmap ", "Copyright 1990-2023 Adobe."),
        ("hayro-interpret ", "CC0 1.0 Universal"),
        ("hayro-jpeg2000 ", "CC0 1.0 Universal"),
        ("hayro-syntax ", "Copyright 2018 the Kurbo Authors"),
        ("alloc-stdlib ", "Copyright (c) 2016 Dropbox, Inc."),
    ] {
        if !published
            .iter()
            .any(|(key, text)| key.starts_with(prefix) && text.contains(credit))
        {
            return Err(format!("Missing {prefix} credit: {credit}").into());
        }
    }
    Ok(())
}
