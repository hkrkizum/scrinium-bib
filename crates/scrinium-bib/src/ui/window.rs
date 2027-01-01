//! Window defaults shared by the primary host and detached panels.
use gpui::WindowOptions;
pub(super) fn brand_image() -> std::sync::Arc<gpui::Image> {
    use std::sync::{Arc, OnceLock};
    static IMAGE: OnceLock<Arc<gpui::Image>> = OnceLock::new();
    IMAGE
        .get_or_init(|| {
            let png = include_bytes!("../../../../assets/scrinium-bib.png");
            Arc::new(gpui::Image::from_bytes(
                gpui::ImageFormat::Png,
                png.to_vec(),
            ))
        })
        .clone()
}

pub(super) fn window_options() -> WindowOptions {
    WindowOptions {
        app_id: Some("scrinium-bib".into()),
        #[cfg(target_os = "linux")]
        icon: application_icon(),
        ..WindowOptions::default()
    }
}

#[cfg(target_os = "linux")]
fn application_icon() -> Option<std::sync::Arc<image::RgbaImage>> {
    use std::sync::{Arc, OnceLock};
    static ICON: OnceLock<Option<Arc<image::RgbaImage>>> = OnceLock::new();
    ICON.get_or_init(|| {
        match image::load_from_memory_with_format(&brand_image().bytes, image::ImageFormat::Png) {
            Ok(img) => Some(Arc::new(img.into_rgba8())),
            Err(error) => {
                eprintln!("Application icon unavailable: {error}");
                None
            }
        }
    })
    .clone()
}

#[test]
#[cfg(target_os = "linux")]
fn application_icon_is_shared_between_x11_windows() -> Result<(), &'static str> {
    let one = window_options();
    let icon = one.icon.ok_or("missing window icon")?;
    assert_eq!(one.app_id.as_deref(), Some("scrinium-bib"));
    assert_eq!(icon.dimensions(), (128, 128));
    assert_eq!(icon.get_pixel(0, 0).0[3], 0);
    assert!(std::sync::Arc::ptr_eq(
        &icon,
        &window_options().icon.ok_or("missing second icon")?
    ));
    Ok(())
}
