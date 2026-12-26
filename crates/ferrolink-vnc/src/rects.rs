//! Pixel writes into the framebuffer, and the bounds and copy helpers of the rectangle encodings.

use ferrolink_session::{Framebuffer, Rect};

use crate::error::{protocol, VncError};

/// Largest framebuffer side, in pixels.
pub(crate) const MAX_DIM: u16 = 8192;
/// Largest cursor side, in pixels.
pub(crate) const MAX_CURSOR: u16 = 512;

/// Fails unless `rect` lies inside a framebuffer of `width` x `height`.
pub(crate) fn check_bounds(width: u16, height: u16, rect: Rect) -> Result<(), VncError> {
    let right = u32::from(rect.x) + u32::from(rect.w);
    let bottom = u32::from(rect.y) + u32::from(rect.h);
    if right > u32::from(width) || bottom > u32::from(height) {
        return Err(protocol("rectangle lies outside the framebuffer"));
    }
    Ok(())
}

/// Writes one row of server pixels at (`x`, `y`). `stride` is the bytes per source pixel (3 or
/// 4): the first three bytes are R, G, B; alpha is set to 0xFF.
pub(crate) fn put_row(
    fb: &mut Framebuffer,
    x: usize,
    y: usize,
    src: &[u8],
    stride: usize,
) -> Result<(), VncError> {
    let count = src.len() / stride;
    let width = usize::from(fb.width);
    if x + count > width || y >= usize::from(fb.height) {
        return Err(protocol("pixel write outside the framebuffer"));
    }
    let start = (y * width + x) * 4;
    let dst = fb
        .pixels
        .get_mut(start..start + count * 4)
        .ok_or_else(|| protocol("pixel write outside the framebuffer"))?;
    for (d, s) in dst
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(src.chunks_exact(stride))
    {
        for (out, value) in d.iter_mut().take(3).zip(s) {
            *out = *value;
        }
        if let Some(alpha) = d.get_mut(3) {
            *alpha = 0xFF;
        }
    }
    Ok(())
}

/// CopyRect: copies the `dst`-sized area at (`sx`, `sy`) to `dst`. Overlap is safe.
pub(crate) fn copy_rect(fb: &mut Framebuffer, sx: u16, sy: u16, dst: Rect) -> Result<(), VncError> {
    let source = Rect {
        x: sx,
        y: sy,
        w: dst.w,
        h: dst.h,
    };
    check_bounds(fb.width, fb.height, source)?;
    check_bounds(fb.width, fb.height, dst)?;
    let row_bytes = usize::from(dst.w) * 4;
    let stride = usize::from(fb.width) * 4;
    let height = usize::from(dst.h);
    // Copy bottom-up when moving down, so a row is read before it is overwritten.
    let moving_down = dst.y > sy;
    for i in 0..height {
        let row = if moving_down { height - 1 - i } else { i };
        let from = (usize::from(sy) + row) * stride + usize::from(sx) * 4;
        let to = (usize::from(dst.y) + row) * stride + usize::from(dst.x) * 4;
        if from + row_bytes > fb.pixels.len() || to + row_bytes > fb.pixels.len() {
            return Err(protocol("copy outside the framebuffer"));
        }
        fb.pixels.copy_within(from..from + row_bytes, to);
    }
    Ok(())
}

/// Builds RGBA for a cursor: colour from `pixels` (4 bytes per pixel), alpha from the 1-bit
/// `mask` (rows padded to a byte, most significant bit first).
pub(crate) fn cursor_rgba(pixels: &[u8], mask: &[u8], width: usize) -> Vec<u8> {
    let stride = width.div_ceil(8);
    let mut out = Vec::with_capacity(pixels.len());
    for (index, px) in pixels.as_chunks::<4>().0.iter().enumerate() {
        let (row, col) = (index / width.max(1), index % width.max(1));
        let bits = mask.get(row * stride + col / 8).copied().unwrap_or(0);
        let alpha = if (bits >> (7 - col % 8)) & 1 == 1 {
            0xFF
        } else {
            0
        };
        out.extend_from_slice(&[px[0], px[1], px[2], alpha]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_rect_handles_overlap_downwards() {
        let mut fb = Framebuffer::new(2, 3);
        for (i, byte) in fb.pixels.iter_mut().enumerate() {
            *byte = u8::try_from(i).unwrap_or(0);
        }
        let before = fb.pixels.clone();
        let dst = Rect {
            x: 0,
            y: 1,
            w: 2,
            h: 2,
        };
        copy_rect(&mut fb, 0, 0, dst).unwrap_or(());
        assert_eq!(fb.pixels[8..16], before[0..8]);
    }

    #[test]
    fn cursor_mask_sets_alpha() {
        let pixels = [1, 2, 3, 0, 4, 5, 6, 0];
        let rgba = cursor_rgba(&pixels, &[0b1000_0000, 0], 2);
        assert_eq!(rgba, [1, 2, 3, 0xFF, 4, 5, 6, 0]);
    }

    #[test]
    fn bounds_are_checked() {
        let rect = Rect {
            x: 10,
            y: 0,
            w: 6,
            h: 1,
        };
        assert!(check_bounds(15, 4, rect).is_err());
        assert!(check_bounds(16, 4, rect).is_ok());
    }
}
