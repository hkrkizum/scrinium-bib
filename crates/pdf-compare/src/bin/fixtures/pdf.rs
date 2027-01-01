//! One embedded TrueType subset per text document, or one RGB image for a scan.
use super::{
    cases::{Artwork, Case, Line, PLOTS},
    font::metrics,
    raster,
};
use flate2::{Compression, write::ZlibEncoder};
use pdf_compare::Result;
use pdf_writer::{
    Content, Filter, Finish, Name, Pdf, Rect, Ref, Str,
    types::{CidFontType, FontFlags, SystemInfo, UnicodeCmap},
};
use std::{collections::BTreeMap, io::Write};
use subsetter::GlyphRemapper;
use ttf_parser::{Face, GlyphId, name_id};

const FONT: Name = Name(b"F1");
const IMAGE: Name = Name(b"Scan");
const IDENTITY: SystemInfo = SystemInfo {
    registry: Str(b"Adobe"),
    ordering: Str(b"Identity"),
    supplement: 0,
};

fn compress(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(bytes)?;
    Ok(encoder.finish()?)
}

#[derive(Default)]
struct Subset {
    glyphs: GlyphRemapper,
    unicode: BTreeMap<u16, char>,
}

impl Subset {
    fn draw(&mut self, content: &mut Content, face: &Face, line: &Line) -> Result<()> {
        let mut x = f32::from(line.x);
        content.begin_text().next_line(x, f32::from(line.y));
        for run in &line.runs {
            let size = f32::from(run.size);
            let mut encoded = Vec::new();
            for ch in run.text.chars() {
                let (id, advance) = metrics(face, ch)?;
                let cid = self.glyphs.remap(id.0);
                if let Some(previous) = self.unicode.insert(cid, ch)
                    && previous != ch
                {
                    return Err("ambiguous Unicode mapping for subset glyph".into());
                }
                encoded.extend_from_slice(&cid.to_be_bytes());
                x += size * advance / f32::from(face.units_per_em());
            }
            if x > 570. || line.y + i16::from(run.rise) < 20 {
                return Err("text outside margins".into());
            }
            content
                .set_font(FONT, size)
                .set_rise(f32::from(run.rise))
                .show(Str(&encoded));
        }
        content.end_text();
        Ok(())
    }

    fn embed(self, face: &Face, pdf: &mut Pdf, font: Ref, next: &mut Ref) -> Result<()> {
        let descendant = next.bump();
        let descriptor = next.bump();
        let file = next.bump();
        let cmap = next.bump();
        let postscript = face
            .names()
            .into_iter()
            .filter(|n| n.name_id == name_id::POST_SCRIPT_NAME)
            .find_map(|n| n.to_string())
            .ok_or("missing TrueType PostScript name")?;
        let subset_name = format!("AAAAAA+{postscript}");
        let name = Name(subset_name.as_bytes());
        let scale = 1000. / f32::from(face.units_per_em());
        let mut unicode = UnicodeCmap::new(
            Name(b"Fixture-UCS"),
            SystemInfo {
                ordering: Str(b"UCS"),
                ..IDENTITY
            },
        );
        for (cid, ch) in self.unicode {
            unicode.pair(cid, ch);
        }
        pdf.stream(cmap, &unicode.finish());
        pdf.type0_font(font)
            .base_font(name)
            .encoding_predefined(Name(b"Identity-H"))
            .descendant_font(descendant)
            .to_unicode(cmap);

        let widths = self
            .glyphs
            .remapped_gids()
            .map(|id| {
                face.glyph_hor_advance(GlyphId(id))
                    .map(|width| f32::from(width) * scale)
                    .ok_or("missing glyph advance")
            })
            .collect::<std::result::Result<Vec<_>, _>>()?;
        pdf.cid_font(descendant)
            .subtype(CidFontType::Type2)
            .base_font(name)
            .system_info(IDENTITY)
            .font_descriptor(descriptor)
            .cid_to_gid_map_predefined(Name(b"Identity"))
            .widths()
            .consecutive(0, widths);
        let bounds = face.global_bounding_box();
        let to_pdf = |v: i16| f32::from(v) * scale;
        pdf.font_descriptor(descriptor)
            .name(name)
            .flags(FontFlags::SYMBOLIC)
            .bbox(Rect::new(
                to_pdf(bounds.x_min),
                to_pdf(bounds.y_min),
                to_pdf(bounds.x_max),
                to_pdf(bounds.y_max),
            ))
            .italic_angle(face.italic_angle())
            .ascent(to_pdf(face.ascender()))
            .descent(to_pdf(face.descender()))
            .cap_height(to_pdf(face.capital_height().unwrap_or(face.ascender())))
            .stem_v(80.)
            .font_file2(file);
        let subset = subsetter::subset(face.raw_face().data, 0, &self.glyphs)?;
        pdf.stream(file, &compress(&subset)?)
            .filter(Filter::FlateDecode)
            .pair(Name(b"Length1"), i32::try_from(subset.len())?);
        Ok(())
    }
}

fn plots(content: &mut Content) {
    for (index, y) in PLOTS.into_iter().enumerate() {
        let y = f32::from(y);
        content.set_stroke_rgb(0.75, 0.78, 0.82);
        for tick in -4..=4 {
            let height = y + (tick * 20) as f32;
            content.move_to(48., height).line_to(552., height).stroke();
        }
        for curve in 0..6 {
            let color = curve as f32;
            content
                .set_stroke_rgb(color / 6., 0.22, 0.82 - color / 8.)
                .move_to(48., y);
            for i in 1..=1008 {
                let t = f64::from(i) / 1008.;
                let amplitude =
                    80. * (t * 25. * (index + 1) as f64).sin() * (-f64::from(curve) * t).exp();
                content.line_to(48. + (504. * t) as f32, y + amplitude as f32);
            }
            content.stroke();
        }
    }
}

/// Use a single PDF resource shared by the pages of each synthetic work.
pub(super) fn render(case: &Case, bytes: &[u8]) -> Result<Vec<u8>> {
    let face = Face::parse(bytes, 0)?;
    if face.tables().glyf.is_none() {
        return Err("expected TrueType glyph outlines".into());
    }
    let mut pdf = Pdf::new();
    let mut next = Ref::new(1);
    let catalog = next.bump();
    let tree = next.bump();
    let resource = next.bump();
    let mut ids = Vec::new();
    let mut subset = Subset::default();
    let scan = matches!(case.artwork, Artwork::Scan);
    pdf.catalog(catalog).pages(tree);
    for lines in &case.pages {
        let id = next.bump();
        let stream = next.bump();
        ids.push(id);
        let mut page = pdf.page(id);
        page.parent(tree)
            .media_box(Rect::new(0., 0., 600., 800.))
            .contents(stream);
        let mut content = Content::new();
        if scan {
            page.resources().x_objects().pair(IMAGE, resource);
            content
                .transform([600., 0., 0., 800., 0., 0.])
                .x_object(IMAGE);
        } else {
            page.resources().fonts().pair(FONT, resource);
            for line in lines {
                subset.draw(&mut content, &face, line)?;
            }
            if matches!(case.artwork, Artwork::Plots) {
                plots(&mut content);
            }
        }
        page.finish();
        pdf.stream(stream, &compress(&content.finish())?)
            .filter(Filter::FlateDecode);
    }
    pdf.pages(tree).count(i32::try_from(ids.len())?).kids(ids);
    if scan {
        let data = compress(&raster::records(&face)?)?;
        let mut image = pdf.image_xobject(resource, &data);
        image
            .width(raster::WIDTH as i32)
            .height(raster::HEIGHT as i32)
            .bits_per_component(8)
            .filter(Filter::FlateDecode);
        image.color_space().device_rgb();
    } else {
        subset.embed(&face, &mut pdf, resource, &mut next)?;
    }
    Ok(pdf.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_vector_plots_keep_their_grid_and_full_curve_resolution() -> Result<()> {
        let mut content = Content::new();
        plots(&mut content);
        let operators = String::from_utf8(content.finish().into_vec())?;
        assert_eq!(
            operators.lines().filter(|line| *line == "S").count(),
            3 * (9 + 6)
        );
        assert_eq!(
            operators
                .lines()
                .filter(|line| line.ends_with(" l"))
                .count(),
            3 * (9 + 6 * 1008)
        );
        Ok(())
    }

    #[test]
    fn broken_fonts_fail_before_rendering() {
        assert!(render(&super::super::cases::english(), b"not a font").is_err());
    }
}
