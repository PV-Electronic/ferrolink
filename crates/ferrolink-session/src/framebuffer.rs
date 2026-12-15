//! Owned by T-020: the shared RGBA framebuffer helpers and dirty rectangle bookkeeping.

use std::time::Duration;

use tokio::time::Instant;

use crate::api::{Framebuffer, Rect};

/// At most one `FrameUpdated` event per this interval.
pub(crate) const EMIT_INTERVAL: Duration = Duration::from_millis(8);
/// More pending rectangles than this are merged into one bounding rectangle.
pub(crate) const MAX_RECTS: usize = 16;

impl Framebuffer {
    /// A black, transparent buffer of the given size.
    pub(crate) fn new(width: u16, height: u16) -> Self {
        Self {
            width,
            height,
            pixels: vec![0; usize::from(width) * usize::from(height) * 4],
        }
    }

    /// Copies `r` from `src` (RGBA, `src_width` x `src_height`) into this buffer. The
    /// rectangle is clipped to the buffer; a source of another size or length is ignored, so a
    /// server cannot make this panic. Alpha is forced to 0xFF: bitmap updates leave it undefined.
    pub(crate) fn copy_region_rgba(
        &mut self,
        src: &[u8],
        src_width: u16,
        src_height: u16,
        r: Rect,
    ) {
        if src_width != self.width
            || src_height != self.height
            || src.len() != self.pixels.len()
            || r.x >= self.width
            || r.y >= self.height
        {
            return;
        }
        let stride = usize::from(self.width) * 4;
        let columns = usize::from(r.w.min(self.width - r.x));
        let rows = usize::from(r.h.min(self.height - r.y));
        let bytes = columns * 4;
        for y in usize::from(r.y)..usize::from(r.y) + rows {
            let start = y * stride + usize::from(r.x) * 4;
            let dst = &mut self.pixels[start..start + bytes];
            dst.copy_from_slice(&src[start..start + bytes]);
            dst.iter_mut().skip(3).step_by(4).for_each(|a| *a = 0xFF);
        }
    }
}

/// Smallest rectangle that contains all of `rects`; `None` for an empty slice.
fn bounding(rects: &[Rect]) -> Option<Rect> {
    let first = rects.first()?;
    let (mut left, mut top) = (u32::from(first.x), u32::from(first.y));
    let (mut right, mut bottom) = (left + u32::from(first.w), top + u32::from(first.h));
    for r in rects {
        left = left.min(u32::from(r.x));
        top = top.min(u32::from(r.y));
        right = right.max(u32::from(r.x) + u32::from(r.w));
        bottom = bottom.max(u32::from(r.y) + u32::from(r.h));
    }
    let to = |v: u32| u16::try_from(v).unwrap_or(u16::MAX);
    Some(Rect {
        x: to(left),
        y: to(top),
        w: to(right - left),
        h: to(bottom - top),
    })
}

/// Collects dirty rectangles and releases them at most once per `EMIT_INTERVAL`.
#[derive(Default)]
pub(crate) struct DirtyRects {
    pending: Vec<Rect>,
    last_emit: Option<Instant>,
}

impl DirtyRects {
    /// Adds rectangles; more than `MAX_RECTS` pending ones collapse into their bounding box.
    pub(crate) fn add(&mut self, rects: impl IntoIterator<Item = Rect>) {
        self.pending.extend(rects);
        if self.pending.len() > MAX_RECTS {
            if let Some(all) = bounding(&self.pending) {
                self.pending = vec![all];
            }
        }
    }

    /// Forgets everything (the desktop size changed, the rectangles are meaningless now).
    pub(crate) fn clear(&mut self) {
        self.pending.clear();
    }

    /// When pending rectangles may be released; `None` if there are none.
    pub(crate) fn deadline(&self) -> Option<Instant> {
        if self.pending.is_empty() {
            return None;
        }
        Some(
            self.last_emit
                .map_or_else(Instant::now, |t| t + EMIT_INTERVAL),
        )
    }

    /// The pending rectangles if the interval since the last release has passed.
    pub(crate) fn take(&mut self, now: Instant) -> Option<Vec<Rect>> {
        let due = self.deadline()?;
        if now < due {
            return None;
        }
        self.last_emit = Some(now);
        Some(std::mem::take(&mut self.pending))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: u16, y: u16, w: u16, h: u16) -> Rect {
        Rect { x, y, w, h }
    }

    #[test]
    fn framebuffer_copy_region_rgba() {
        // 4x3 source, every pixel is (x, y, 7, 0 = undefined alpha).
        let mut src = Vec::new();
        for y in 0..3_u8 {
            for x in 0..4_u8 {
                src.extend([x, y, 7, 0]);
            }
        }
        let mut fb = Framebuffer::new(4, 3);
        fb.copy_region_rgba(&src, 4, 3, rect(1, 1, 2, 2));
        let px = |fb: &Framebuffer, x: usize, y: usize| fb.pixels[(y * 4 + x) * 4..][..4].to_vec();
        assert_eq!(px(&fb, 1, 1), [1, 1, 7, 255]);
        assert_eq!(px(&fb, 2, 2), [2, 2, 7, 255]);
        // Outside the rectangle nothing changed.
        assert_eq!(px(&fb, 0, 0), [0, 0, 0, 0]);
        assert_eq!(px(&fb, 3, 1), [0, 0, 0, 0]);
        assert_eq!(px(&fb, 1, 0), [0, 0, 0, 0]);

        // A rectangle that sticks out is clipped, one that starts outside is ignored.
        fb.copy_region_rgba(&src, 4, 3, rect(3, 2, 50, 50));
        assert_eq!(px(&fb, 3, 2), [3, 2, 7, 255]);
        fb.copy_region_rgba(&src, 4, 3, rect(9, 9, 2, 2));
        // A source of another size is ignored.
        let mut other = Framebuffer::new(2, 2);
        other.copy_region_rgba(&src, 4, 3, rect(0, 0, 2, 2));
        assert!(other.pixels.iter().all(|b| *b == 0));
    }

    #[tokio::test(start_paused = true)]
    async fn dirty_rect_coalescing() {
        let mut dirty = DirtyRects::default();
        assert_eq!(dirty.deadline(), None);
        dirty.add([rect(0, 0, 10, 10), rect(20, 30, 5, 5)]);
        let now = Instant::now();
        // The first batch goes out at once, as two rectangles.
        assert_eq!(
            dirty.take(now),
            Some(vec![rect(0, 0, 10, 10), rect(20, 30, 5, 5)])
        );
        // A second batch within 8 ms waits.
        dirty.add([rect(1, 1, 2, 2)]);
        assert_eq!(dirty.take(now + Duration::from_millis(7)), None);
        // More than 16 rectangles become one bounding rectangle.
        dirty.add((0..20).map(|i| rect(i * 10, i * 5, 4, 4)));
        let out = dirty.take(now + Duration::from_millis(8)).expect("due");
        assert_eq!(out, vec![rect(0, 0, 194, 99)]);
        assert_eq!(dirty.deadline(), None);
        assert_eq!(dirty.take(now + Duration::from_millis(100)), None);
    }
}
