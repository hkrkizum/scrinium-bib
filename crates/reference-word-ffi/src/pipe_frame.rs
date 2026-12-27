//! Portable single-message framing. Handles on Windows are always in NOWAIT
//! mode. Partial operations share the same deadline as the initial handshake.

use std::{
    io::{self, ErrorKind, Read, Write},
    time::{Duration, Instant},
};

pub(crate) const MAX: usize = 131_072;

pub(crate) fn endpoint(pid: u32, nonce: u128) -> String {
    format!("{pid:08x}{nonce:032x}")
}

pub(crate) fn server_pid(name: &str) -> io::Result<u32> {
    if name.len() != 40 || !name.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(ErrorKind::InvalidInput.into());
    }
    let pid = u32::from_str_radix(&name[..8], 16).map_err(|_| ErrorKind::InvalidInput)?;
    if pid == 0 || name[8..].bytes().all(|b| b == b'0') {
        return Err(ErrorKind::InvalidInput.into());
    }
    Ok(pid)
}

pub(crate) fn deadline(timeout: Duration) -> io::Result<Instant> {
    Instant::now()
        .checked_add(timeout)
        .filter(|_| !timeout.is_zero())
        .ok_or_else(|| ErrorKind::InvalidInput.into())
}

pub(crate) fn retry<T>(
    until: Instant,
    mut operation: impl FnMut() -> io::Result<T>,
) -> io::Result<T> {
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(ErrorKind::TimedOut.into());
        }
        match operation() {
            // A Windows byte pipe in PIPE_NOWAIT mode reports ERROR_NO_DATA.
            Err(e) if e.kind() == ErrorKind::WouldBlock || e.raw_os_error() == Some(232) => {
                std::thread::sleep(left.min(Duration::from_millis(10)));
            }
            result => return result,
        }
    }
}

pub(crate) fn validate(bytes: &[u8]) -> io::Result<()> {
    if !(1..=MAX).contains(&bytes.len()) {
        return Err(ErrorKind::InvalidInput.into());
    }
    Ok(())
}

pub(crate) fn send(out: &mut impl Write, bytes: &[u8], until: Instant) -> io::Result<()> {
    validate(bytes)?;
    let header = (bytes.len() as u32).to_le_bytes();
    for mut buf in [&header[..], bytes] {
        while !buf.is_empty() {
            let written = retry(until, || match out.write(buf)? {
                0 => Err(ErrorKind::WouldBlock.into()),
                n => Ok(n),
            })?;
            buf = &buf[written..];
        }
    }
    Ok(())
}

pub(crate) fn read(input: &mut impl Read, until: Instant) -> io::Result<Vec<u8>> {
    let mut fill = |mut buf: &mut [u8]| -> io::Result<()> {
        while !buf.is_empty() {
            let n = retry(until, || input.read(buf))?;
            if n == 0 {
                return Err(ErrorKind::UnexpectedEof.into());
            }
            buf = &mut buf[n..];
        }
        Ok(())
    };
    let mut header = [0; 4];
    fill(&mut header)?;
    let size = u32::from_le_bytes(header) as usize;
    if !(1..=MAX).contains(&size) {
        return Err(ErrorKind::InvalidData.into());
    }
    let mut bytes = vec![0; size];
    fill(&mut bytes)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn endpoint_is_an_opaque_local_name_with_a_nonzero_server_pid() {
        let name = endpoint(42, 1234);
        assert_eq!(server_pid(&name).ok(), Some(42));
        for invalid in [
            r"\\remote\pipe\evil",
            "bad",
            &endpoint(0, 1),
            &endpoint(2, 0),
            &format!("{name}x"),
        ] {
            assert!(server_pid(invalid).is_err());
        }
    }

    #[test]
    fn bounded_frames_round_trip_and_reject_invalid_lengths_before_allocating() -> io::Result<()> {
        let until = deadline(Duration::from_secs(1))?;
        let data = vec![0x42; 131_072];
        let mut wire = Vec::new();
        send(&mut wire, &data, until)?;
        assert_eq!(read(&mut Cursor::new(wire), until)?, data);
        for len in [0_u32, 131_073, u32::MAX] {
            let result = read(&mut Cursor::new(len.to_le_bytes()), until);
            assert!(matches!(result, Err(e) if e.kind() == io::ErrorKind::InvalidData));
        }
        assert!(read(&mut Cursor::new([2, 0, 0, 0, 1]), until).is_err());
        assert!(send(&mut Vec::new(), &[], until).is_err());
        assert!(send(&mut Vec::new(), &vec![0; 131_073], until).is_err());
        Ok(())
    }

    #[test]
    fn expired_or_unrepresentable_deadlines_fail_closed() {
        assert!(deadline(Duration::ZERO).is_err());
        assert!(deadline(Duration::MAX).is_err());
        let result = send(&mut Vec::new(), &[1], Instant::now());
        assert!(matches!(result, Err(e) if e.kind() == io::ErrorKind::TimedOut));
    }
}
