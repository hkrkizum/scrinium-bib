use super::*;
use hayro::hayro_syntax::Pdf;

// A 100 by 80 point crop with a red top-left and a blue bottom-right quadrant.
fn quadrants(rotation: u16) -> Result<Pdf, Error> {
    let data = "1 0 0 rg 10 45 50 40 re f 0 0 1 rg 60 5 50 40 re f";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 120 90] /CropBox [10 5 110 85] /Rotate {rotation} /Resources << >> /Contents 4 0 R >>"
        ),
        format!("<< /Length {} >>\nstream\n{data}\nendstream", data.len()),
    ];
    let mut bytes = String::from("%PDF-1.7\n");
    let mut xref = String::from("xref\n0 5\n0000000000 65535 f \n");
    for (i, object) in objects.iter().enumerate() {
        xref.push_str(&format!("{:010} 00000 n \n", bytes.len()));
        bytes.push_str(&format!("{} 0 obj\n{object}\nendobj\n", i + 1));
    }
    let offset = bytes.len();
    bytes.push_str(&format!(
        "{xref}trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{offset}\n%%EOF\n"
    ));
    Pdf::new(bytes.into_bytes()).map_err(|_| Error::Damaged)
}

#[test]
fn white_background_and_bgra_channels_follow_page_rotation() -> Result<(), Error> {
    const RED: [u8; 4] = [0, 0, 255, 255];
    const BLUE: [u8; 4] = [255, 0, 0, 255];
    const WHITE: [u8; 4] = [255; 4];
    for (rotation, corners) in [
        (0, [RED, WHITE, WHITE, BLUE]),
        (90, [WHITE, RED, BLUE, WHITE]),
        (180, [BLUE, WHITE, WHITE, RED]),
        (270, [WHITE, BLUE, RED, WHITE]),
    ] {
        let doc = quadrants(rotation)?;
        let page = doc.pages().first().ok_or(Error::Damaged)?;
        let (w, h) = if rotation % 180 == 0 {
            (200, 160)
        } else {
            (160, 200)
        };
        let bytes = render(page, &RenderCache::new(), (w, h), [0, 0, w, h])?;
        assert_eq!(bytes.len(), (w * h * 4) as usize);
        let pixels = bytes.as_chunks::<4>().0;
        let indices = [0, w - 1, (h - 1) * w, h * w - 1];
        assert_eq!(indices.map(|i| pixels[i as usize]), corners);
        let tile = render(page, &RenderCache::new(), (w, h), [33, 17, 125, 109])?;
        assert_eq!(tile.len(), 125 * 109 * 4);
        for (y, row) in tile.as_chunks::<{ 125 * 4 }>().0.iter().enumerate() {
            let start = ((y + 17) * w as usize + 33) * 4;
            assert_eq!(row, &bytes[start..start + row.len()]);
        }
    }
    Ok(())
}

#[test]
fn a_small_edge_tile_does_not_require_a_full_page_buffer() -> Result<(), Error> {
    let doc = quadrants(0)?;
    let page = doc.pages().first().ok_or(Error::Damaged)?;
    let edge = render(
        page,
        &RenderCache::new(),
        (32768, 26214),
        [32767, 26213, 1, 1],
    )?;
    assert_eq!(edge, [255, 0, 0, 255]);
    Ok(())
}

#[test]
fn rejects_out_of_range_requests_before_allocation() -> Result<(), Error> {
    let doc = quadrants(0)?;
    let page = doc.pages().first().ok_or(Error::Damaged)?;
    for (size, crop) in [
        ((1, 1), [0, 0, 0, 1]),
        ((1, 1), [0, 0, 1, 0]),
        ((1, 1), [0, 1, 1, 1]),
        ((100, 100), [99, 99, 2, 1]),
        ((100, 100), [u32::MAX, 0, 2, 1]),
        ((100, 100), [0, 1, 1, u32::MAX]),
        ((32769, 1), [0, 0, 1, 1]),
        ((3000, 2000), [0, 0, 3000, 2000]),
    ] {
        assert!(matches!(
            render(page, &RenderCache::new(), size, crop),
            Err(Error::TooLarge)
        ));
    }
    Ok(())
}
