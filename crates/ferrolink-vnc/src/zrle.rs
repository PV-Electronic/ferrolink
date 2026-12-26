//! ZRLE (encoding 16): zlib-compressed 64x64 tiles. One zlib stream serves the whole connection.

use ferrolink_session::{Framebuffer, Rect};
use flate2::{Decompress, FlushDecompress, Status};
use parking_lot::Mutex;

use crate::error::{protocol, VncError};
use crate::rects::put_row;

const TILE: usize = 64;
/// Largest compressed ZRLE rectangle, in bytes.
pub(crate) const MAX_BLOCK: usize = 32 * 1024 * 1024;

/// The zlib state of a connection. ZRLE rectangles continue one stream.
pub(crate) struct Zrle {
    zlib: Decompress,
}

impl Zrle {
    /// A fresh zlib stream with a zlib header.
    pub(crate) fn new() -> Self {
        Self {
            zlib: Decompress::new(true),
        }
    }

    /// Decodes one ZRLE rectangle `rect` whose compressed bytes are `block`, into `fb`.
    pub(crate) fn decode(
        &mut self,
        block: &[u8],
        rect: Rect,
        fb: &Mutex<Framebuffer>,
    ) -> Result<(), VncError> {
        let mut inflate = Inflate {
            zlib: &mut self.zlib,
            input: block,
            pos: 0,
        };
        let (w, h) = (usize::from(rect.w), usize::from(rect.h));
        let (x0, y0) = (usize::from(rect.x), usize::from(rect.y));
        let mut tile = Vec::new();
        for ty in (0..h).step_by(TILE) {
            let th = (h - ty).min(TILE);
            for tx in (0..w).step_by(TILE) {
                let tw = (w - tx).min(TILE);
                tile.clear();
                tile.resize(tw * th * 3, 0);
                decode_tile(&mut inflate, tw, th, &mut tile)?;
                let mut guard = fb.lock();
                for (row, pixels) in tile.chunks_exact(tw * 3).enumerate() {
                    put_row(&mut guard, x0 + tx, y0 + ty + row, pixels, 3)?;
                }
            }
        }
        inflate.finish()
    }
}

/// Reads decompressed bytes of one rectangle from the connection's zlib stream.
struct Inflate<'a> {
    zlib: &'a mut Decompress,
    input: &'a [u8],
    pos: usize,
}

impl Inflate<'_> {
    /// Runs the decompressor once. Returns the bytes produced and whether the stream ended.
    fn step(&mut self, out: &mut [u8]) -> Result<(usize, bool), VncError> {
        let rest = self.input.get(self.pos..).unwrap_or(&[]);
        let in_before = self.zlib.total_in();
        let out_before = self.zlib.total_out();
        let status = self
            .zlib
            .decompress(rest, out, FlushDecompress::None)
            .map_err(|error| protocol(format!("zrle data is not valid zlib: {error}")))?;
        let consumed = usize::try_from(self.zlib.total_in() - in_before)
            .unwrap_or(0)
            .min(rest.len());
        let produced = usize::try_from(self.zlib.total_out() - out_before).unwrap_or(0);
        self.pos += consumed;
        Ok((produced, status == Status::StreamEnd))
    }

    fn read_exact(&mut self, out: &mut [u8]) -> Result<(), VncError> {
        let mut filled = 0;
        while filled < out.len() {
            let before = self.pos;
            let (produced, ended) = self.step(&mut out[filled..])?;
            if produced == 0 && self.pos == before {
                return Err(protocol("zrle data ended early"));
            }
            filled += produced;
            if ended && filled < out.len() {
                return Err(protocol("zrle stream ended early"));
            }
        }
        Ok(())
    }

    fn read_u8(&mut self) -> Result<u8, VncError> {
        let mut byte = [0u8; 1];
        self.read_exact(&mut byte)?;
        Ok(byte[0])
    }

    /// Consumes the rest of the rectangle's input. Extra output is an error.
    fn finish(mut self) -> Result<(), VncError> {
        let mut scratch = [0u8; 64];
        while self.pos < self.input.len() {
            let before = self.pos;
            let (produced, _) = self.step(&mut scratch)?;
            if produced > 0 {
                return Err(protocol("zrle data is longer than its rectangle"));
            }
            if self.pos == before {
                return Err(protocol("zrle data has trailing bytes"));
            }
        }
        Ok(())
    }
}

fn decode_tile(
    inflate: &mut Inflate<'_>,
    tw: usize,
    th: usize,
    tile: &mut [u8],
) -> Result<(), VncError> {
    let total = tw * th;
    match inflate.read_u8()? {
        0 => inflate.read_exact(tile),
        1 => {
            let mut colour = [0u8; 3];
            inflate.read_exact(&mut colour)?;
            fill(tile, 0, total, &colour);
            Ok(())
        }
        sub @ 2..=16 => packed(inflate, usize::from(sub), tw, th, tile),
        128 => plain_rle(inflate, total, tile),
        sub @ 130..=255 => palette_rle(inflate, usize::from(sub - 128), total, tile),
        sub => Err(protocol(format!("unknown zrle tile type {sub}"))),
    }
}

fn read_palette(inflate: &mut Inflate<'_>, size: usize) -> Result<Vec<u8>, VncError> {
    let mut palette = vec![0u8; size * 3];
    inflate.read_exact(&mut palette)?;
    Ok(palette)
}

/// Packed palette: 1, 2 or 4 bits per pixel, rows padded to whole bytes.
fn packed(
    inflate: &mut Inflate<'_>,
    size: usize,
    tw: usize,
    th: usize,
    tile: &mut [u8],
) -> Result<(), VncError> {
    let palette = read_palette(inflate, size)?;
    let bits = match size {
        2 => 1,
        3..=4 => 2,
        _ => 4,
    };
    let mask = (1u8 << bits) - 1;
    let mut row = vec![0u8; (tw * bits).div_ceil(8)];
    for ty in 0..th {
        inflate.read_exact(&mut row)?;
        for tx in 0..tw {
            let bit = tx * bits;
            let byte = row.get(bit / 8).copied().unwrap_or(0);
            let shift = 8 - bits - bit % 8;
            let index = usize::from((byte >> shift) & mask);
            let colour = palette
                .get(index * 3..index * 3 + 3)
                .ok_or_else(|| protocol("zrle palette index out of range"))?;
            put_pixel(tile, ty * tw + tx, colour)?;
        }
    }
    Ok(())
}

/// Plain RLE: (colour, run) pairs in raster order.
fn plain_rle(inflate: &mut Inflate<'_>, total: usize, tile: &mut [u8]) -> Result<(), VncError> {
    let mut pos = 0;
    while pos < total {
        let mut colour = [0u8; 3];
        inflate.read_exact(&mut colour)?;
        let run = read_run(inflate, total - pos)?;
        fill(tile, pos, run, &colour);
        pos += run;
    }
    Ok(())
}

/// Palette RLE: an index byte, with the top bit set when a run length follows.
fn palette_rle(
    inflate: &mut Inflate<'_>,
    size: usize,
    total: usize,
    tile: &mut [u8],
) -> Result<(), VncError> {
    let palette = read_palette(inflate, size)?;
    let mut pos = 0;
    while pos < total {
        let byte = inflate.read_u8()?;
        let index = usize::from(byte & 0x7F);
        let colour = palette
            .get(index * 3..index * 3 + 3)
            .ok_or_else(|| protocol("zrle palette index out of range"))?;
        let run = if byte & 0x80 != 0 {
            read_run(inflate, total - pos)?
        } else {
            1
        };
        fill(tile, pos, run, colour);
        pos += run;
    }
    Ok(())
}

/// A run length: 1 plus the sum of the bytes, where 255 means "more follows".
fn read_run(inflate: &mut Inflate<'_>, max: usize) -> Result<usize, VncError> {
    let mut len = 1usize;
    loop {
        let byte = inflate.read_u8()?;
        len = len.saturating_add(usize::from(byte));
        if len > max {
            return Err(protocol("zrle run goes past the tile"));
        }
        if byte != 255 {
            return Ok(len);
        }
    }
}

/// Sets `count` pixels from `start` to `colour`. The caller keeps the range inside the tile.
fn fill(tile: &mut [u8], start: usize, count: usize, colour: &[u8]) {
    for pixel in tile
        .as_chunks_mut::<3>()
        .0
        .iter_mut()
        .skip(start)
        .take(count)
    {
        for (out, value) in pixel.iter_mut().zip(colour) {
            *out = *value;
        }
    }
}

fn put_pixel(tile: &mut [u8], index: usize, colour: &[u8]) -> Result<(), VncError> {
    let pixel = tile
        .get_mut(index * 3..index * 3 + 3)
        .ok_or_else(|| protocol("zrle pixel outside the tile"))?;
    for (out, value) in pixel.iter_mut().zip(colour) {
        *out = *value;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use flate2::write::ZlibEncoder;
    use flate2::Compression;

    use super::*;

    fn inflate_of(data: &[u8]) -> (Decompress, Vec<u8>) {
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
        enc.write_all(data).expect("compress");
        (Decompress::new(true), enc.finish().expect("finish"))
    }

    #[test]
    fn run_stops_at_the_limit_on_a_long_255_run() {
        // 100 000 bytes of 255 would mean a run of about 25 million pixels.
        let (mut zlib, block) = inflate_of(&vec![255u8; 100_000]);
        let mut inflate = Inflate {
            zlib: &mut zlib,
            input: &block,
            pos: 0,
        };
        let result = read_run(&mut inflate, 16);
        assert!(matches!(result, Err(VncError::Protocol(_))));
    }

    #[test]
    fn run_sums_its_bytes_within_the_limit() {
        let (mut zlib, block) = inflate_of(&[255, 255, 3]);
        let mut inflate = Inflate {
            zlib: &mut zlib,
            input: &block,
            pos: 0,
        };
        assert!(matches!(read_run(&mut inflate, 1000), Ok(514)));
    }
}
