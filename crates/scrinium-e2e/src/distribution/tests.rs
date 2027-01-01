use super::*;
use serde_json::json;

#[test]
fn check_release_profile_against_bytes_including_nuls() {
    let markers = [
        "word-standard\t",
        "project-word-start\t",
        "preview-body\t",
        "preview-pages\t",
        "draft-standard\t",
    ];
    let valid = markers.join("\0");
    assert!(markers_ok(valid.as_bytes()).is_ok());
    for m in markers {
        assert!(markers_ok(valid.replace(m, "").as_bytes()).is_err());
    }
    for marker in [
        "ScriniumEditButton",
        "--word-docx-check",
        "--word-pick",
        "word-setup-title\t",
        "scrinium_word.dll",
        "SCRINIUM_WRITER_LIBRARY",
    ] {
        assert!(markers_ok(format!("{valid}\0{marker}").as_bytes()).is_err());
    }
}

#[test]
fn dependency_probe_catches_extra_and_missing_libraries() {
    for bad in [
        "libxkbcommon.so",
        "libxcb-xkb",
        "libunknown.so.1 => not found",
    ] {
        assert!(linux::dependencies(bad, "").is_err());
    }
    assert!(linux::dependencies("libxcb.so", "libxkbcommon-x11.so.0").is_err());
    assert!(linux::dependencies("libxcb.so", "libGL.so").is_ok());
}

#[test]
fn compare_linux_and_windows_catalogs_and_reject_duplicate_titles() {
    let rows = json!([{"title":"A","text":"B"},{"title":"A","text":"C"}]);
    assert!(credits::catalog(&rows).is_err());
    assert!(credits::catalog(&json!([{"title":"A","text":" "}])).is_err());
    let valid = json!([{"title":"A","text":"B"}]);
    assert_eq!(
        credits::catalog(&valid)
            .ok()
            .and_then(|v| v.get("A").copied()),
        Some("B")
    );
}

#[test]
fn menu_and_geometry_are_independent_of_child_exit_status() -> Result {
    let mut frame = vec![];
    for n in [1_u32, 1, 1, 612_f32.to_bits()] {
        frame.extend_from_slice(&n.to_le_bytes())
    }
    frame.extend([10, 250, 250, 255]);
    workers::single(&frame)?;
    assert!(workers::single(&frame[..frame.len() - 1]).is_err());
    let mut bad = frame.clone();
    bad[16] = 255;
    assert!(workers::single(&bad).is_err());
    for (idx, n) in [
        (0, 2),
        (1, 0),
        (2, u32::MAX),
        (3, 0),
        (3, f32::NAN.to_bits()),
    ] {
        let mut bad = frame.clone();
        bad[4 * idx..4 * idx + 4].copy_from_slice(&n.to_le_bytes());
        assert!(workers::single(&bad).is_err());
    }
    Ok(())
}

#[test]
fn page_map_and_final_clamped_page_must_match() -> Result {
    let mut map = vec![];
    let mut stream = vec![];
    let push = |out: &mut Vec<u8>, n: u32| out.extend_from_slice(&n.to_le_bytes());
    push(&mut map, 2);
    push(&mut map, 1);
    push(&mut map, 9);
    map.extend(b"Last page");
    for _ in 0..2 {
        for n in [612_f32.to_bits(), 780_f32.to_bits(), 1] {
            push(&mut map, n)
        }
        map.extend([0; 28]);
    }
    push(&mut stream, map.len() as u32);
    stream.extend(map);
    for pixel in [0, 1, 1] {
        for n in [2, 1, 1, 612_f32.to_bits()] {
            push(&mut stream, n)
        }
        stream.extend([pixel, 200, 200, 255]);
    }
    workers::stream(&stream)?;
    for cut in 0..stream.len() {
        assert!(workers::stream(&stream[..cut]).is_err())
    }
    let end = stream.len();
    stream[end - 4] = 0;
    assert!(workers::stream(&stream).is_err());
    stream[end - 4] = 1;
    stream.push(0);
    assert!(workers::stream(&stream).is_err());
    Ok(())
}

#[test]
fn pdf_worker_requires_positioned_glyphs_colours_and_frame_order() -> Result {
    use crate::documents::manuscripts::frame;
    let mut stream = vec![];
    let sample = "Scrinium PDF\nviewer";
    let glyphs = sample
        .chars()
        .map(|c| json!([c.to_string(), [0, 0, 0, 0]]))
        .collect::<Vec<_>>();
    frame(&mut stream, &json!({"Ready":1}))?;
    frame(
        &mut stream,
        &json!({"Image":{"width":120,"height":80,"text":sample,"glyphs":glyphs}}),
    )?;
    let raster = stream.len();
    stream.extend([0, 0, 255, 255]);
    stream.resize(raster + 120 * 80 * 4, 255);
    frame(&mut stream, &json!({"Text":{"index":0,"text":sample}}))?;
    frame(
        &mut stream,
        &json!({"Tile":{"page_width":3000,"page_height":2000,"x":0,"y":1000}}),
    )?;
    let tile = stream.len();
    stream.resize(tile + 4_000_000, 255);
    stream[tile + 4..tile + 7].fill(0);
    frame(&mut stream, &json!({"Found":0}))?;
    workers::pdf_response(&stream)?;
    for index in [raster, raster + 2, tile + 5, stream.len() - 2] {
        stream[index] ^= 1;
        assert!(workers::pdf_response(&stream).is_err());
        stream[index] ^= 1;
    }
    assert!(workers::pdf_response(&stream[..tile + 200]).is_err());
    frame(&mut stream, &json!({"Failed":"Stopped"}))?;
    workers::pdf_response(&stream)?;
    stream.push(0);
    assert!(workers::pdf_response(&stream).is_err());
    Ok(())
}
