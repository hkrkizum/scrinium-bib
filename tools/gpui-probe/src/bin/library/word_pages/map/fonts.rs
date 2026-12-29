//! A missing Japanese font can select a Simplified Chinese glyph even
//! with a Japanese face installed. Supplement WordCraft's lookup table in
//! the worker's temporary document, before pagination and PDF rendering.
use wordcraft_doc::Document;

const MINCHO: &[&str] = &[
    "Yu Mincho",
    "MS Mincho",
    "MS PMincho",
    "BIZ UDMincho",
    "BIZ UDPMincho",
    "Hiragino Mincho ProN",
    "Noto Serif CJK JP",
    "Noto Serif JP",
    "IPAexMincho",
    "IPAMincho",
    "\u{6e38}\u{660e}\u{671d}",
    "\u{6e38}\u{660e}\u{671d}\u{4f53}",
    "\u{ff2d}\u{ff33} \u{660e}\u{671d}",
    "\u{ff2d}\u{ff33} \u{ff30}\u{660e}\u{671d}",
];

const GOTHIC: &[&str] = &[
    "Yu Gothic",
    "Meiryo",
    "MS Gothic",
    "MS PGothic",
    "BIZ UDGothic",
    "BIZ UDPGothic",
    "Hiragino Sans",
    "Hiragino Kaku Gothic ProN",
    "Noto Sans CJK JP",
    "Noto Sans JP",
    "IPAexGothic",
    "IPAGothic",
    "\u{6e38}\u{30b4}\u{30b7}\u{30c3}\u{30af}",
    "\u{6e38}\u{30b4}\u{30b7}\u{30c3}\u{30af}\u{4f53}",
    "\u{ff2d}\u{ff33} \u{30b4}\u{30b7}\u{30c3}\u{30af}",
    "\u{ff2d}\u{ff33} \u{ff30}\u{30b4}\u{30b7}\u{30c3}\u{30af}",
    "\u{30e1}\u{30a4}\u{30ea}\u{30aa}",
];

pub(crate) fn prepare(doc: &mut Document) {
    let fonts = wordcraft_fonts::FontDb::global();
    supplement(doc, |name| fonts.has_family(name));
}

pub(super) fn supplement(doc: &mut Document, installed: impl Fn(&str) -> bool) {
    let mincho = MINCHO.iter().copied().find(|name| installed(name));
    let gothic = GOTHIC.iter().copied().find(|name| installed(name));
    let Some(fallback) = mincho.or(gothic) else {
        return;
    };
    let aliases = &mut doc.settings.font_alt_names;
    for (families, face) in [(MINCHO, mincho), (GOTHIC, gothic)] {
        let face = face.unwrap_or(fallback);
        for &family in families {
            if installed(family) {
                continue;
            }
            match aliases
                .iter_mut()
                .find(|(name, _)| name.eq_ignore_ascii_case(family))
            {
                // Some fontTable.xml files supply the English name for
                // the same missing family. Preserve all other alternatives.
                Some((_, alt))
                    if families.iter().any(|f| f.eq_ignore_ascii_case(alt)) && !installed(alt) =>
                {
                    *alt = face.into()
                }
                Some(_) => (),
                None => aliases.push((family.into(), face.into())),
            }
        }
    }
    let style = &doc.styles.default_chr;
    let japanese = style.lang_ea.as_deref().map_or(
        doc.settings.theme_ea_script.as_deref() == Some("Jpan"),
        |language| {
            language
                .split('-')
                .next()
                .is_some_and(|s| s.eq_ignore_ascii_case("ja"))
        },
    );
    if japanese && style.font_ea.is_none() && style.font_ea_theme.is_none() {
        std::sync::Arc::make_mut(&mut doc.styles)
            .default_chr
            .font_ea = Some(fallback.into());
    }
}
