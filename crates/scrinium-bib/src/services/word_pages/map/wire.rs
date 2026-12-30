//! The worker sends one page map per document. Validate lengths before
//! allocating, and reject partial maps, invalid UTF-8 or dangling indices.
use super::*;
use std::io::{self, ErrorKind::InvalidData};

fn word(bytes: &mut &[u8]) -> io::Result<u32> {
    Ok(u32::from_le_bytes(
        bytes
            .split_off(..4)
            .ok_or(InvalidData)?
            .try_into()
            .map_err(|_| InvalidData)?,
    ))
}

fn count(bytes: &mut &[u8], max: usize) -> io::Result<usize> {
    let n = word(bytes)? as usize;
    if n > max {
        return Err(InvalidData.into());
    }
    Ok(n)
}

impl Atlas {
    pub(crate) fn encode(&self) -> io::Result<Vec<u8>> {
        if !self.valid() {
            return Err(InvalidData.into());
        }
        let mut bytes = Vec::new();
        for n in [self.pages.len(), self.paragraphs.len()] {
            bytes.extend_from_slice(&(n as u32).to_le_bytes());
        }
        for p in &self.paragraphs {
            bytes.extend_from_slice(&(p.len() as u32).to_le_bytes());
            bytes.extend_from_slice(p.as_bytes());
        }
        for sheet in &self.pages {
            bytes.extend_from_slice(&sheet.width.to_le_bytes());
            bytes.extend_from_slice(&sheet.height.to_le_bytes());
            bytes.extend_from_slice(&(sheet.runs.len() as u32).to_le_bytes());
            for r in &sheet.runs {
                for n in [r.paragraph, r.start, r.end] {
                    bytes.extend_from_slice(&(n as u32).to_le_bytes());
                }
                for n in [r.x, r.y, r.w, r.h] {
                    bytes.extend_from_slice(&n.to_le_bytes());
                }
            }
        }
        Ok(bytes)
    }

    pub(crate) fn decode(mut bytes: &[u8]) -> io::Result<Self> {
        let pages = count(&mut bytes, MAX_PAGES)?;
        let paragraphs = count(&mut bytes, MAX_PARAGRAPHS)?;
        let mut map = Self::default();
        let mut remaining = MAX_TEXT;
        for _ in 0..paragraphs {
            let len = count(&mut bytes, remaining)?;
            let p = bytes.split_off(..len).ok_or(InvalidData)?;
            map.paragraphs
                .push(std::str::from_utf8(p).map_err(|_| InvalidData)?.into());
            remaining -= len;
        }
        remaining = MAX_RUNS;
        for _ in 0..pages {
            let width = f32::from_bits(word(&mut bytes)?);
            let height = f32::from_bits(word(&mut bytes)?);
            let n = count(&mut bytes, remaining)?;
            remaining -= n;
            if n > bytes.len() / 28 {
                return Err(InvalidData.into());
            }
            let mut runs = Vec::with_capacity(n);
            for _ in 0..n {
                runs.push(Run {
                    paragraph: word(&mut bytes)? as usize,
                    start: word(&mut bytes)? as usize,
                    end: word(&mut bytes)? as usize,
                    x: f32::from_bits(word(&mut bytes)?),
                    y: f32::from_bits(word(&mut bytes)?),
                    w: f32::from_bits(word(&mut bytes)?),
                    h: f32::from_bits(word(&mut bytes)?),
                });
            }
            map.pages.push(Sheet {
                width,
                height,
                runs,
            });
        }
        if !bytes.is_empty() || !map.valid() {
            return Err(InvalidData.into());
        }
        Ok(map)
    }
}
