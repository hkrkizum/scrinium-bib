//! Offline notices shared by the dialog and distribution checks.

mod view;

pub(super) use self::view::open;
use flate2::read::ZlibDecoder;

#[derive(serde::Deserialize, serde::Serialize)]
struct Notice {
    title: String,
    text: String,
}

fn notices() -> serde_json::Result<Vec<Notice>> {
    let data = include_bytes!(concat!(env!("OUT_DIR"), "/licenses.z"));
    serde_json::from_reader(ZlibDecoder::new(data.as_slice()))
}

/// Export the exact notices displayed in the dialog without initializing GPUI.
pub(super) fn export() -> serde_json::Result<()> {
    serde_json::to_writer(std::io::stdout().lock(), &notices()?)
}

#[cfg(test)]
mod tests {
    #[test]
    fn bundled_notices_are_available_without_the_runtime() -> serde_json::Result<()> {
        let rows = super::notices()?;
        for (prefix, credit) in [
            ("Scrinium Bib", "MIT License"),
            ("CSL - styles and locales", "Citation Style Language"),
            ("hayro ", "Copyright (c) The Hayro Authors"),
            ("hayro-font ", "Foxit Software Inc."),
            ("hayro-font ", "Copyright 2014 PDFium Authors."),
            ("hayro-cmap ", "Copyright 1990-2023 Adobe."),
            ("hayro-interpret ", "CC0 1.0 Universal"),
            ("hayro-jpeg2000 ", "CC0 1.0 Universal"),
            ("hayro-syntax ", "Copyright 2018 the Kurbo Authors"),
            ("alloc-stdlib ", "Copyright (c) 2016 Dropbox, Inc."),
            ("wordcraft-docx ", "WordCraft contributors"),
            ("wordcraft-fonts ", "The Inter Project Authors"),
            ("wordcraft-fonts ", "The JetBrains Mono Project Authors"),
            ("wordcraft-fonts ", "Adobe"),
            ("craft-docx ", "craft-libs contributors"),
            ("craft-libs - NOTICE", "FOGRA51"),
            ("krilla ", "Laurenz Stampfl"),
            ("krilla ", "CC0 1.0 Universal"),
            ("wuff ", "WOFF2 Authors"),
            ("gpui ", "License"),
        ] {
            assert!(
                rows.iter()
                    .any(|row| row.title.starts_with(prefix) && row.text.contains(credit)),
                "Missing notice: {prefix} {credit}"
            );
        }
        Ok(())
    }
}
