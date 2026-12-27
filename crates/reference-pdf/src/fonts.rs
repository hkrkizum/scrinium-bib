//! Resolve only missing fonts. Embedded PDFs and the standard 14 fonts do
//! not trigger host font discovery. Never interpret a PDF font name as a path.
use fontdb::{Database, Family, Query, Weight};
use hayro::hayro_interpret::{
    InterpreterSettings,
    font::{FallbackFontQuery, FontData, FontQuery},
    hayro_cmap::CidFamily,
};
use std::sync::{Arc, LazyLock, Mutex};

fn fallback(font: &FallbackFontQuery) -> Option<(FontData, u32)> {
    static DB: LazyLock<Database> = LazyLock::new(|| {
        let mut db = Database::new();
        db.load_system_fonts();
        db
    });
    let families: &[&str] = match font.character_collection.as_ref().map(|cc| &cc.family) {
        Some(CidFamily::AdobeJapan1) => &[
            "BIZ UDPGothic",
            "BIZ UDGothic",
            "Yu Gothic",
            "Meiryo",
            "MS Gothic",
            "Noto Sans CJK JP",
            "Noto Sans JP",
            "IPAGothic",
        ],
        Some(CidFamily::AdobeGB1) => &["Microsoft YaHei", "SimSun", "Noto Sans CJK SC"],
        Some(CidFamily::AdobeCNS1) => &["Microsoft JhengHei", "MingLiU", "Noto Sans CJK TC"],
        Some(CidFamily::AdobeKorea1) => &["Malgun Gothic", "Gulim", "Noto Sans CJK KR"],
        _ => &[],
    };
    let names: Vec<_> = font
        .font_family
        .iter()
        .map(String::as_str)
        .chain(families.iter().copied())
        .map(Family::Name)
        .collect();
    let id = font
        .post_script_name
        .as_ref()
        .and_then(|name| {
            DB.faces()
                .find(|face| face.post_script_name == *name)
                .map(|face| face.id)
        })
        .or_else(|| {
            DB.query(&Query {
                families: &names,
                weight: if font.is_bold {
                    Weight::BOLD
                } else {
                    Weight::NORMAL
                },
                ..Default::default()
            })
        })?;
    // Keep at most one host face for the lifetime of this document worker.
    type LastFace = Option<(fontdb::ID, FontData, u32)>;
    static LAST: Mutex<LastFace> = Mutex::new(None);
    let mut last = LAST.lock().ok()?;
    if let Some((key, data, index)) = last.as_ref()
        && *key == id
    {
        return Some((data.clone(), *index));
    }
    let (data, index) =
        DB.with_face_data(id, |bytes, idx| (Arc::new(bytes.to_vec()) as FontData, idx))?;
    *last = Some((id, data.clone(), index));
    Some((data, index))
}

pub(super) fn settings() -> InterpreterSettings {
    InterpreterSettings {
        font_resolver: Arc::new(|query| match query {
            FontQuery::Standard(font) => Some(font.get_font_data()),
            FontQuery::Fallback(font) => {
                fallback(font).or_else(|| Some(font.pick_standard_font().get_font_data()))
            }
        }),
        ..Default::default()
    }
}
