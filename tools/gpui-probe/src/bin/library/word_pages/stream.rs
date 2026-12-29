//! Private, bounded framing for the layout worker. A session owns one immutable
//! DOCX or ODT, one text map, and a sequence of zero-based page requests.
use super::{Atlas, LIMIT, Page, engine};
use std::{
    io::{self, Read, Write},
    sync::Arc,
};

const MAX_MAP: usize = 32 * 1024 * 1024;
// Low 16 bits select a sheet (the atlas holds at most 50,000). Bits 16..30
// cap the long edge, with zero retaining the original 3072-pixel limit.
// Bit 31 requests a cheaper preview for a narrow or low-density screen.
const COMPACT: u32 = 1 << 31;

/// Both endpoints operate on opaque private pipes; no pathname is sent.
/// Document and atlas are length-prefixed. Each LE u32 request gets a single
/// fixed-size header and exactly one tightly packed RGBA raster.
fn send(out: &mut impl Write, bytes: &[u8], limit: usize) -> io::Result<()> {
    if bytes.is_empty() || bytes.len() > limit {
        return Err(io::ErrorKind::InvalidData.into());
    }
    out.write_all(&(bytes.len() as u32).to_le_bytes())?;
    out.write_all(bytes)?;
    out.flush()
}

fn read_u32(input: &mut impl Read) -> io::Result<u32> {
    let mut buf = [0; 4];
    input.read_exact(&mut buf)?;
    Ok(u32::from_le_bytes(buf))
}

fn receive(input: &mut impl Read, limit: usize) -> io::Result<Vec<u8>> {
    let size = read_u32(input)? as usize;
    if size == 0 || size > limit {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut data = vec![0; size];
    input.read_exact(&mut data)?;
    Ok(data)
}

fn next_index(input: &mut impl Read) -> io::Result<Option<(usize, bool, u16)>> {
    // EOF between commands closes a session cleanly. A partial command is
    // invalid, including a prefix followed by EOF.
    let mut data = [0; 4];
    if input.read(&mut data[..1])? == 0 {
        return Ok(None);
    }
    input.read_exact(&mut data[1..])?;
    let command = u32::from_le_bytes(data);
    let cap = match ((command & !COMPACT) >> 16) as u16 {
        0 => engine::MAX_SIDE,
        n => engine::edge(n),
    };
    Ok(Some((
        usize::from(command as u16),
        command & COMPACT != 0,
        cap,
    )))
}

pub(super) fn serve(input: &mut impl Read, out: &mut impl Write) -> io::Result<()> {
    let bytes = receive(input, LIMIT)?;
    let book = engine::Layout::new(&bytes)?;
    drop(bytes);
    send(out, &book.atlas().encode()?, MAX_MAP)?;
    while let Some((index, compact, cap)) = next_index(input)? {
        book.write_page(index, compact, cap, out)?;
        out.flush()?;
    }
    Ok(())
}

fn read_map(input: &mut impl Read) -> io::Result<Atlas> {
    // decode verifies all dimensions, UTF-8 offsets, geometry and limits.
    Atlas::decode(&receive(input, MAX_MAP)?)
}

fn read_page(input: &mut impl Read, map: Arc<Atlas>, index: usize, cap: u16) -> io::Result<Page> {
    let count = read_u32(input)? as usize;
    let width = read_u32(input)?;
    let height = read_u32(input)?;
    let points = f32::from_bits(read_u32(input)?);
    if count == 0
        || count != map.pages.len()
        || points != map.pages[index.min(count - 1)].width
        || !engine::valid_size(width, height, cap)
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut rgba = vec![0; (width * height * 4) as usize];
    input.read_exact(&mut rgba)?;
    Ok(Page {
        count,
        width,
        height,
        points,
        rgba,
        map,
    })
}

pub(super) fn request(
    output: &mut impl Write,
    input: &mut impl Read,
    map: &mut Option<Arc<Atlas>>,
    docx: &[u8],
    index: usize,
    compact: bool,
    cap: u16,
) -> io::Result<Page> {
    let atlas = match map {
        Some(existing) => existing,
        None => {
            send(output, docx, LIMIT)?;
            map.insert(Arc::new(read_map(input)?))
        }
    };
    let index = index.min(atlas.pages.len() - 1);
    let cap = engine::edge(cap);
    let command = index as u32 | (u32::from(cap) << 16) | if compact { COMPACT } else { 0 };
    output.write_all(&command.to_le_bytes())?;
    output.flush()?;
    read_page(input, atlas.clone(), index, cap)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn truncated_or_oversized_frames_never_authorize_rendering() {
        for mut data in [&[0, 0, 0][..], &[0; 4], &[0xff; 4], &[4, 0, 0, 0, 23]] {
            assert!(receive(&mut data, MAX_MAP).is_err());
        }
        assert!(send(&mut Vec::new(), &[4; 8], 7).is_err());
        assert!(next_index(&mut &[0, 0][..]).is_err());
    }

    #[test]
    fn one_layout_can_vary_the_long_edge_without_changing_page_coordinates()
    -> Result<(), Box<dyn std::error::Error>> {
        let bytes = wordcraft_docx::write(&Default::default())?;
        let mut input = Vec::new();
        send(&mut input, &bytes, LIMIT)?;
        for command in [256 << 16, COMPACT | (1 << 16), 0] {
            input.extend(command.to_le_bytes());
        }
        let mut wire = Vec::new();
        serve(&mut &input[..], &mut wire)?;
        let mut stream = Cursor::new(wire);
        let atlas = Arc::new(read_map(&mut stream)?);
        for (low, high) in [(255, 256), (7, 8), (2000, 3072)] {
            let page = read_page(&mut stream, atlas.clone(), 0, high as u16)?;
            assert!((low..=high).contains(&page.width.max(page.height)));
            assert_eq!(page.points, atlas.pages[0].width);
        }
        Ok(())
    }

    #[test]
    fn one_layout_can_render_multiple_pages_until_eof() -> Result<(), Box<dyn std::error::Error>> {
        let bytes = wordcraft_docx::write(&Default::default())?;
        let mut input = Vec::new();
        send(&mut input, &bytes, LIMIT)?;
        for index in [0_u32, u32::MAX >> 1, 1_u32 << 31] {
            input.extend(index.to_le_bytes());
        }
        let mut wire = Vec::new();
        serve(&mut &input[..], &mut wire)?;
        let mut stream = Cursor::new(wire);
        let atlas = Arc::new(read_map(&mut stream)?);
        let first = read_page(&mut stream, atlas.clone(), 0, engine::MAX_SIDE)?;
        let second = read_page(&mut stream, atlas, usize::MAX, engine::MAX_SIDE)?;
        let compact = read_page(&mut stream, second.map.clone(), 0, engine::MAX_SIDE)?;
        assert_eq!(first.count, 1);
        assert_eq!(first.width.div_ceil(2), compact.width);
        assert_eq!(first.height.div_ceil(2), compact.height);
        assert_eq!(first.rgba, second.rgba);
        assert!(Arc::ptr_eq(&first.map, &second.map));
        assert_eq!(stream.position() as usize, stream.get_ref().len());
        Ok(())
    }

    #[test]
    fn raster_geometry_must_match_a_bounded_page_on_this_snapshot()
    -> Result<(), Box<dyn std::error::Error>> {
        let bytes = wordcraft_docx::write(&Default::default())?;
        let mut input = Vec::new();
        send(&mut input, &bytes, LIMIT)?;
        let mut wire = Vec::new();
        serve(&mut &input[..], &mut wire)?;
        let atlas = Arc::new(read_map(&mut &wire[..])?);
        for values in [
            [1, 1, 1, f32::NAN.to_bits()],
            [2, 1, 1, atlas.pages[0].width.to_bits()],
            [1, u32::MAX, 1, atlas.pages[0].width.to_bits()],
            [1, 1, 1, (atlas.pages[0].width + 1.).to_bits()],
        ] {
            let mut data: Vec<u8> = values.into_iter().flat_map(u32::to_le_bytes).collect();
            data.extend([0; 4]);
            assert!(read_page(&mut &data[..], atlas.clone(), 0, engine::MAX_SIDE).is_err());
        }
        Ok(())
    }
}
