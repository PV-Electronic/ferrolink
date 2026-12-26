//! Encoders for the client messages of RFB 3.8 and the encoding numbers we use.

use ferrolink_session::Rect;

/// Raw pixels.
pub(crate) const ENC_RAW: i32 = 0;
/// Copy a rectangle that is already on screen.
pub(crate) const ENC_COPYRECT: i32 = 1;
/// Zlib run-length tiles.
pub(crate) const ENC_ZRLE: i32 = 16;
/// Pseudo encoding: the desktop size changed.
pub(crate) const ENC_DESKTOP_SIZE: i32 = -223;
/// Pseudo encoding: the server sends the pointer image.
pub(crate) const ENC_CURSOR: i32 = -239;

/// Encodings we announce, most preferred first.
pub(crate) const ENCODINGS: [i32; 5] = [
    ENC_ZRLE,
    ENC_COPYRECT,
    ENC_RAW,
    ENC_DESKTOP_SIZE,
    ENC_CURSOR,
];

/// Largest clipboard text in either direction, in bytes.
pub(crate) const CLIPBOARD_MAX: usize = 1024 * 1024;

/// SetPixelFormat: 32 bits, depth 24, little endian, R at byte 0, G at 1, B at 2.
pub(crate) fn set_pixel_format() -> Vec<u8> {
    vec![
        0, 0, 0, 0, // type and padding
        32, 24, 0, 1, // bits per pixel, depth, big endian, true colour
        0, 255, 0, 255, 0, 255, // red, green and blue maximum
        0, 8, 16, // red, green and blue shift
        0, 0, 0, // padding
    ]
}

/// SetEncodings with the given encoding numbers.
pub(crate) fn set_encodings(encodings: &[i32]) -> Vec<u8> {
    let count = u16::try_from(encodings.len()).unwrap_or(u16::MAX);
    let mut out = vec![2, 0];
    out.extend_from_slice(&count.to_be_bytes());
    for encoding in encodings {
        out.extend_from_slice(&encoding.to_be_bytes());
    }
    out
}

/// FramebufferUpdateRequest for `rect`.
pub(crate) fn update_request(incremental: bool, rect: Rect) -> [u8; 10] {
    let x = rect.x.to_be_bytes();
    let y = rect.y.to_be_bytes();
    let w = rect.w.to_be_bytes();
    let h = rect.h.to_be_bytes();
    [
        3,
        u8::from(incremental),
        x[0],
        x[1],
        y[0],
        y[1],
        w[0],
        w[1],
        h[0],
        h[1],
    ]
}

/// KeyEvent for an X11 keysym.
pub(crate) fn key_event(keysym: u32, down: bool) -> [u8; 8] {
    let k = keysym.to_be_bytes();
    [4, u8::from(down), 0, 0, k[0], k[1], k[2], k[3]]
}

/// PointerEvent with a button mask (bit 0 left, 1 middle, 2 right, 3 up, 4 down, 5 left, 6 right).
pub(crate) fn pointer_event(mask: u8, x: u16, y: u16) -> [u8; 6] {
    let x = x.to_be_bytes();
    let y = y.to_be_bytes();
    [5, mask, x[0], x[1], y[0], y[1]]
}

/// ClientCutText. Characters above 0xFF become `?`. `None` when the text is too large.
pub(crate) fn client_cut_text(text: &str) -> Option<Vec<u8>> {
    let latin1: Vec<u8> = text
        .chars()
        .map(|ch| u8::try_from(u32::from(ch)).unwrap_or(b'?'))
        .collect();
    if latin1.len() > CLIPBOARD_MAX {
        return None;
    }
    let len = u32::try_from(latin1.len()).unwrap_or(u32::MAX);
    let mut out = vec![6, 0, 0, 0];
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(&latin1);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_and_pointer_bytes() {
        assert_eq!(key_event(0xFFE1, true), [4, 1, 0, 0, 0, 0, 0xFF, 0xE1]);
        assert_eq!(key_event(0xFFE1, false)[1], 0);
        assert_eq!(
            pointer_event(0b0000_1001, 0x0102, 0x0304),
            [5, 9, 1, 2, 3, 4]
        );
    }

    #[test]
    fn cut_text_is_latin1() {
        let bytes = client_cut_text("aä€").unwrap_or_default();
        assert_eq!(bytes, [6, 0, 0, 0, 0, 0, 0, 3, b'a', 0xE4, b'?']);
    }

    #[test]
    fn pixel_format_and_encodings() {
        assert_eq!(set_pixel_format().len(), 20);
        let enc = set_encodings(&[ENC_ZRLE]);
        assert_eq!(enc, [2, 0, 0, 1, 0, 0, 0, 16]);
    }
}
