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
        for title in ["Scrinium Bib", "PDFium", "PDFium - licenses/freetype.txt"] {
            assert!(
                rows.iter()
                    .any(|row| row.title == title && !row.text.is_empty())
            );
        }
        assert!(rows.iter().any(|row| row.title.starts_with("gpui ")));
        Ok(())
    }
}
