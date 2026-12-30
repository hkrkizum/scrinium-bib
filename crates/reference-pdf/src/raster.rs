//! Rasterization of a page or a visible crop in viewer pixels.
use crate::types::Error;
use hayro::hayro_interpret::util::TransformExt;
use hayro::hayro_syntax::page::Page;
use hayro::kurbo::Affine;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::vello_cpu::{PixmapMut, RasterizerSettings, RenderContext, Resources, TargetInit};
use hayro::{RenderCache, RenderSettings, render_into};

// Match the viewer's virtual page span and preview allocation limits.
const MAX_AXIS: u32 = 32768;
const MAX_PIXELS: u32 = 4_000_000;

/// Render a top-left [x, y, width, height] crop of a page scaled to `size`.
/// The result is packed BGRA8 on opaque white, in display row order.
pub(super) fn render<'a>(
    page: &'a Page<'a>,
    cache: &RenderCache<'a>,
    (width, height): (u32, u32),
    [x, y, w, h]: [u32; 4],
) -> Result<Vec<u8>, Error> {
    if width > MAX_AXIS
        || height > MAX_AXIS
        || w == 0
        || h == 0
        || w > width.saturating_sub(x)
        || h > height.saturating_sub(y)
        || w * h > MAX_PIXELS
    {
        return Err(Error::TooLarge);
    }
    let (pw, ph) = page.render_dimensions();
    if !pw.is_finite() || !ph.is_finite() || pw <= 0. || ph <= 0. {
        return Err(Error::Damaged);
    }

    // Use identical scaling for every tile. Translate in device pixels after
    // PDF crop, rotation and y inversion. Only build a crop-sized scene.
    let transform = Affine::translate((-f64::from(x), -f64::from(y)))
        * Affine::scale_non_uniform(
            f64::from(width) / f64::from(pw),
            f64::from(height) / f64::from(ph),
        )
        * page.initial_transform(true).to_kurbo();
    let mut scene = RenderContext::new(w as u16, h as u16);
    render_into(
        page,
        cache,
        &crate::fonts::settings(),
        &RenderSettings::default(),
        &mut scene,
        transform,
    );
    scene.flush();

    // Render directly to the IPC buffer. Vello writes premultiplied RGBA.
    let mut pixels = vec![0; (w * h * 4) as usize];
    let target =
        PixmapMut::new(scene.width(), scene.height(), &mut pixels).ok_or(Error::Damaged)?;
    scene.render_with(
        target,
        &mut Resources::default(),
        RasterizerSettings {
            target_init: TargetInit::Clear(WHITE),
            ..Default::default()
        },
    );
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Ok(pixels)
}

#[cfg(test)]
mod tests;
