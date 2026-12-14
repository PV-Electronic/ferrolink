//! Frame boundaries and the few wire structures the security layer reads (MS-RDPBCGR 2.2.8.1.2,
//! 2.2.9.1.2, 2.2.1.3, 2.2.1.4). Every function returns an error for short or inconsistent
//! input; none indexes without a bounds check.

use super::Error;

/// Longest frame: a TPKT length is 16 bits.
pub(crate) const MAX_FRAME: usize = 0xffff;
/// Fast-path lengths use 15 bits.
const MAX_FAST_PATH: usize = 0x7fff;
/// Smallest TPKT frame that can hold an X.224 data header.
const MIN_TPKT: usize = 7;

/// Fast-path header bits 6-7 (`encryptionFlags`).
pub(crate) const FP_SECURE_CHECKSUM: u8 = 0x40;
/// Fast-path header: data is encrypted and preceded by a signature.
pub(crate) const FP_ENCRYPTED: u8 = 0x80;

/// Length of the TPKT or fast-path frame at the start of `data`, if its header is complete.
///
/// `Ok(None)` means more bytes are needed. A header that cannot belong to either framing, or a
/// length shorter than the header itself, is an error: the stream cannot be resynchronised.
pub(crate) fn frame_len(data: &[u8]) -> Result<Option<usize>, Error> {
    let Some(&first) = data.first() else {
        return Ok(None);
    };
    if first == 3 {
        let Some(&[_, _, a, b]) = data.get(..4) else {
            return Ok(None);
        };
        let len = usize::from(u16::from_be_bytes([a, b]));
        return if len < MIN_TPKT {
            Err(Error::Malformed("tpkt length"))
        } else {
            Ok(Some(len))
        };
    }
    if first & 3 != 0 {
        return Err(Error::Malformed("frame header"));
    }
    let Some(&second) = data.get(1) else {
        return Ok(None);
    };
    if second & 0x80 == 0 {
        let len = usize::from(second);
        return if len < 2 {
            Err(Error::Malformed("fast-path length"))
        } else {
            Ok(Some(len))
        };
    }
    let Some(&third) = data.get(2) else {
        return Ok(None);
    };
    let len = usize::from(u16::from_be_bytes([second & 0x7f, third]));
    if len < 3 {
        Err(Error::Malformed("fast-path length"))
    } else {
        Ok(Some(len))
    }
}

/// Splits a fast-path frame into its header byte and everything after the length field.
pub(crate) fn split_fast_path(frame: &[u8]) -> Result<(u8, &[u8]), Error> {
    let bad = || Error::Malformed("fast-path frame");
    let header = *frame.first().ok_or_else(bad)?;
    let start = if frame.get(1).ok_or_else(bad)? & 0x80 == 0 {
        2
    } else {
        3
    };
    Ok((header, frame.get(start..).ok_or_else(bad)?))
}

/// Builds a fast-path frame with the shortest valid length field.
pub(crate) fn join_fast_path(header: u8, signature: &[u8], body: &[u8]) -> Result<Vec<u8>, Error> {
    let short = 2_usize
        .saturating_add(signature.len())
        .saturating_add(body.len());
    let mut out = Vec::with_capacity(short.saturating_add(1));
    out.push(header);
    if short < 0x80 {
        out.push(u8::try_from(short).map_err(|_| Error::Malformed("fast-path length"))?);
    } else if short < MAX_FAST_PATH {
        let long = u16::try_from(short + 1).map_err(|_| Error::Malformed("fast-path length"))?;
        out.extend((0x8000 | long).to_be_bytes());
    } else {
        return Err(Error::Malformed("fast-path length"));
    }
    out.extend_from_slice(signature);
    out.extend_from_slice(body);
    Ok(out)
}

/// Little-endian `u16` at `at`.
pub(crate) fn u16_at(data: &[u8], at: usize) -> Result<u16, Error> {
    let end = at.checked_add(2).ok_or(Error::Malformed("field"))?;
    match data.get(at..end) {
        Some(&[a, b]) => Ok(u16::from_le_bytes([a, b])),
        _ => Err(Error::Malformed("field")),
    }
}

/// Little-endian `u32` at `at`.
pub(crate) fn u32_at(data: &[u8], at: usize) -> Result<u32, Error> {
    let end = at.checked_add(4).ok_or(Error::Malformed("field"))?;
    match data.get(at..end) {
        Some(&[a, b, c, d]) => Ok(u32::from_le_bytes([a, b, c, d])),
        _ => Err(Error::Malformed("field")),
    }
}

/// Offset of the body of a GCC user data block (the byte after its 4-byte header).
///
/// `key` is the H.221 key in front of the blocks (`Duca` from the client, `McDn` from the
/// server), followed by a PER length of one or two bytes.
pub(crate) fn gcc_block(frame: &[u8], key: &[u8; 4], wanted: u16) -> Result<usize, Error> {
    let bad = Error::Malformed("GCC user data");
    let found = frame
        .windows(4)
        .position(|w| w == key)
        .ok_or_else(|| bad.clone())?;
    let mut at = found + 4;
    at += if frame.get(at).ok_or_else(|| bad.clone())? & 0x80 == 0 {
        1
    } else {
        2
    };
    loop {
        let kind = u16_at(frame, at)?;
        let len = usize::from(u16_at(frame, at + 2)?);
        let end = at.checked_add(len).ok_or_else(|| bad.clone())?;
        if len < 4 || end > frame.len() {
            return Err(bad);
        }
        if kind == wanted {
            return Ok(at + 4);
        }
        at = end;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_lengths() {
        assert_eq!(frame_len(&[]), Ok(None));
        assert_eq!(frame_len(&[3]), Ok(None));
        assert_eq!(frame_len(&[3, 0, 1]), Ok(None));
        assert_eq!(frame_len(&[3, 0, 1, 2]), Ok(Some(258)));
        assert_eq!(frame_len(&[0]), Ok(None));
        assert_eq!(frame_len(&[0, 5]), Ok(Some(5)));
        assert_eq!(frame_len(&[0x80, 0x81]), Ok(None));
        assert_eq!(frame_len(&[0, 0x81, 0x02]), Ok(Some(258)));
        assert_eq!(frame_len(&[0x84, 0xff, 0xff]), Ok(Some(0x7fff)));
    }

    #[test]
    fn impossible_frame_headers_are_errors() {
        for bad in [
            &[3, 0, 0, 0][..],
            &[3, 0, 0, 6],
            &[0, 0],
            &[0, 1],
            &[0, 0x80, 2],
            &[1, 5],
            &[2, 5],
            &[0x07, 5],
            &[0xff, 5],
        ] {
            assert!(frame_len(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn fast_path_split_and_join_round_trip() {
        for len in [0_usize, 1, 100, 125, 126, 127, 128, 300, 32_000] {
            let body = vec![0xab; len];
            let frame = join_fast_path(0x04, &[1, 2], &body).expect("join");
            assert_eq!(frame_len(&frame), Ok(Some(frame.len())), "length {len}");
            let (header, rest) = split_fast_path(&frame).expect("split");
            assert_eq!(header, 0x04);
            assert_eq!(rest[..2], [1, 2]);
            assert_eq!(rest[2..], body[..]);
        }
        assert!(join_fast_path(0, &[], &vec![0; MAX_FAST_PATH]).is_err());
        assert!(split_fast_path(&[]).is_err());
        assert!(split_fast_path(&[0]).is_err());
        assert!(split_fast_path(&[0, 0x80]).is_err());
    }

    #[test]
    fn field_readers_check_bounds() {
        assert_eq!(u16_at(&[1, 2], 0), Ok(0x0201));
        assert!(u16_at(&[1, 2], 1).is_err());
        assert!(u16_at(&[1, 2], usize::MAX).is_err());
        assert_eq!(u32_at(&[1, 2, 3, 4], 0), Ok(0x0403_0201));
        assert!(u32_at(&[1, 2, 3], 0).is_err());
        assert!(u32_at(&[], usize::MAX - 1).is_err());
    }

    #[test]
    fn gcc_blocks_are_found_and_bounded() {
        let mut data = b"xxDuca\x10".to_vec();
        data.extend([0x01, 0xc0, 6, 0, 9, 9]);
        data.extend([0x02, 0xc0, 8, 0, 1, 2, 3, 4]);
        assert_eq!(gcc_block(&data, b"Duca", 0xc002), Ok(data.len() - 4));
        assert!(gcc_block(&data, b"Duca", 0xc003).is_err());
        assert!(gcc_block(&data, b"McDn", 0xc002).is_err());
        // block longer than the frame, block shorter than its header, no blocks
        let mut long = data.clone();
        long[9] = 200;
        assert!(gcc_block(&long, b"Duca", 0xc002).is_err());
        let mut short = data.clone();
        short[9] = 2;
        assert!(gcc_block(&short, b"Duca", 0xc002).is_err());
        assert!(gcc_block(b"Duca", b"Duca", 1).is_err());
        assert!(gcc_block(b"Duca\x81", b"Duca", 1).is_err());
    }
}
