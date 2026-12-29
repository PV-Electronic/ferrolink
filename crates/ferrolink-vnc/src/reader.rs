//! Reads server messages: framebuffer updates, pointer images and clipboard text.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use ferrolink_session::{Framebuffer, Rect, SessionEvent};
use parking_lot::Mutex;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::sync::mpsc::UnboundedSender;
use tokio::time::Instant;

use crate::emit::Emitter;
use crate::error::{protocol, VncError};
use crate::messages::{
    update_request, CLIPBOARD_MAX, ENC_COPYRECT, ENC_CURSOR, ENC_DESKTOP_SIZE, ENC_RAW, ENC_ZRLE,
};
use crate::rects::{self, put_row, MAX_CURSOR, MAX_DIM};
use crate::zrle::{Zrle, MAX_BLOCK};

/// At most one `FrameUpdated` per this interval.
const EMIT_INTERVAL: Duration = Duration::from_millis(8);
/// More pending rectangles than this are merged into their bounding box.
const MAX_RECTS: usize = 16;

/// Reads the server's messages and turns them into framebuffer changes and events.
pub(crate) struct Reader {
    fb: Arc<Mutex<Framebuffer>>,
    emitter: Emitter,
    out: UnboundedSender<Vec<u8>>,
    clipboard: Arc<AtomicBool>,
    zrle: Zrle,
    pending: Vec<Rect>,
    last_emit: Option<Instant>,
}

/// Runs `f` with the framebuffer locked. The lock is never held across an await.
fn with_fb<T>(fb: &Mutex<Framebuffer>, f: impl FnOnce(&mut Framebuffer) -> T) -> T {
    let mut guard = fb.lock();
    f(&mut guard)
}

impl Reader {
    /// A reader for one connection.
    pub(crate) fn new(
        fb: Arc<Mutex<Framebuffer>>,
        emitter: Emitter,
        out: UnboundedSender<Vec<u8>>,
        clipboard: Arc<AtomicBool>,
    ) -> Self {
        Self {
            fb,
            emitter,
            out,
            clipboard,
            zrle: Zrle::new(),
            pending: Vec::new(),
            last_emit: None,
        }
    }

    /// Reads messages until the connection fails. Always returns the error that ended it.
    pub(crate) async fn run<R>(mut self, mut input: R) -> VncError
    where
        R: AsyncRead + Unpin,
    {
        loop {
            if let Err(error) = self.message(&mut input).await {
                return error;
            }
        }
    }

    async fn message<R>(&mut self, input: &mut R) -> Result<(), VncError>
    where
        R: AsyncRead + Unpin,
    {
        match input.read_u8().await? {
            0 => self.framebuffer_update(input).await,
            1 => {
                // SetColourMapEntries: read and ignore (we use true colour).
                input.read_u8().await?;
                input.read_u16().await?;
                let count = usize::from(input.read_u16().await?);
                discard(input, count * 6).await
            }
            2 => Ok(()),
            3 => self.cut_text(input).await,
            other => Err(protocol(format!("unknown server message {other}"))),
        }
    }

    async fn framebuffer_update<R>(&mut self, input: &mut R) -> Result<(), VncError>
    where
        R: AsyncRead + Unpin,
    {
        input.read_u8().await?;
        let count = input.read_u16().await?;
        let mut resized = false;
        for _ in 0..count {
            let rect = read_rect_header(input).await?;
            let (rect, encoding) = rect;
            resized |= self.rectangle(input, rect, encoding).await?;
        }
        // Ask for the next change before the frame is emitted, so the server keeps working.
        // After a size change the whole screen is requested again.
        self.send(update_request(!resized, self.screen_rect()))?;
        self.flush().await;
        Ok(())
    }

    /// Handles one rectangle. Returns true for a desktop size change.
    async fn rectangle<R>(
        &mut self,
        input: &mut R,
        rect: Rect,
        encoding: i32,
    ) -> Result<bool, VncError>
    where
        R: AsyncRead + Unpin,
    {
        match encoding {
            ENC_RAW => self.raw(input, rect).await.map(|()| false),
            ENC_COPYRECT => {
                let sx = input.read_u16().await?;
                let sy = input.read_u16().await?;
                with_fb(&self.fb, |fb| rects::copy_rect(fb, sx, sy, rect))?;
                self.mark(rect);
                Ok(false)
            }
            ENC_ZRLE => self.zrle(input, rect).await.map(|()| false),
            ENC_CURSOR => self.cursor(input, rect).await.map(|()| false),
            ENC_DESKTOP_SIZE => self.desktop_size(rect).map(|()| true),
            other => Err(protocol(format!("unsupported encoding {other}"))),
        }
    }

    async fn raw<R>(&mut self, input: &mut R, rect: Rect) -> Result<(), VncError>
    where
        R: AsyncRead + Unpin,
    {
        self.check(rect)?;
        let mut row = vec![0u8; usize::from(rect.w) * 4];
        for dy in 0..usize::from(rect.h) {
            input.read_exact(&mut row).await?;
            let y = usize::from(rect.y) + dy;
            with_fb(&self.fb, |fb| put_row(fb, usize::from(rect.x), y, &row, 4))?;
        }
        self.mark(rect);
        Ok(())
    }

    async fn zrle<R>(&mut self, input: &mut R, rect: Rect) -> Result<(), VncError>
    where
        R: AsyncRead + Unpin,
    {
        self.check(rect)?;
        let len = usize::try_from(input.read_u32().await?).unwrap_or(usize::MAX);
        if len > MAX_BLOCK {
            return Err(protocol("zrle block is too large"));
        }
        let mut block = vec![0u8; len];
        input.read_exact(&mut block).await?;
        self.zrle.decode(&block, rect, &self.fb)?;
        self.mark(rect);
        Ok(())
    }

    async fn cursor<R>(&mut self, input: &mut R, rect: Rect) -> Result<(), VncError>
    where
        R: AsyncRead + Unpin,
    {
        if rect.w == 0 || rect.h == 0 {
            self.emitter.emit(SessionEvent::PointerHidden);
            return Ok(());
        }
        if rect.w > MAX_CURSOR || rect.h > MAX_CURSOR {
            return Err(protocol("cursor is too large"));
        }
        let (w, h) = (usize::from(rect.w), usize::from(rect.h));
        let mut pixels = vec![0u8; w * h * 4];
        input.read_exact(&mut pixels).await?;
        let mut mask = vec![0u8; w.div_ceil(8) * h];
        input.read_exact(&mut mask).await?;
        let rgba = rects::cursor_rgba(&pixels, &mask, w);
        self.emitter.emit(SessionEvent::PointerShape {
            width: rect.w,
            height: rect.h,
            hotspot: (rect.x, rect.y),
            rgba,
        });
        Ok(())
    }

    fn desktop_size(&mut self, rect: Rect) -> Result<(), VncError> {
        if rect.w == 0 || rect.h == 0 || rect.w > MAX_DIM || rect.h > MAX_DIM {
            return Err(protocol("desktop size is out of range"));
        }
        // Frames of the old size go out before the buffer changes.
        self.emit_pending();
        with_fb(&self.fb, |fb| *fb = Framebuffer::new(rect.w, rect.h));
        self.emitter.emit(SessionEvent::Resized {
            width: rect.w,
            height: rect.h,
        });
        Ok(())
    }

    async fn cut_text<R>(&mut self, input: &mut R) -> Result<(), VncError>
    where
        R: AsyncRead + Unpin,
    {
        let mut pad = [0u8; 3];
        input.read_exact(&mut pad).await?;
        let len = input.read_i32().await?;
        if len < 0 {
            // Extended clipboard: not supported, so skip it.
            let n = usize::try_from(len.unsigned_abs()).unwrap_or(usize::MAX);
            if n > CLIPBOARD_MAX {
                return Err(protocol("server clipboard is too large"));
            }
            return discard(input, n).await;
        }
        let n = usize::try_from(len).unwrap_or(usize::MAX);
        if n > CLIPBOARD_MAX {
            return Err(protocol("server clipboard is too large"));
        }
        let mut bytes = vec![0u8; n];
        input.read_exact(&mut bytes).await?;
        if self.clipboard.load(Ordering::Relaxed) {
            let text: String = bytes.iter().map(|&b| char::from(b)).collect();
            self.emitter.emit(SessionEvent::RemoteClipboardText(text));
        }
        Ok(())
    }

    fn check(&self, rect: Rect) -> Result<(), VncError> {
        let (w, h) = with_fb(&self.fb, |fb| (fb.width, fb.height));
        rects::check_bounds(w, h, rect)
    }

    fn screen_rect(&self) -> Rect {
        let (w, h) = with_fb(&self.fb, |fb| (fb.width, fb.height));
        Rect { x: 0, y: 0, w, h }
    }

    fn send(&self, bytes: impl Into<Vec<u8>>) -> Result<(), VncError> {
        self.out.send(bytes.into()).map_err(|_| {
            VncError::Io(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "the writer has stopped",
            ))
        })
    }

    fn mark(&mut self, rect: Rect) {
        if rect.w == 0 || rect.h == 0 {
            return;
        }
        self.pending.push(rect);
        if self.pending.len() > MAX_RECTS {
            let bounds = bounding_box(&self.pending);
            self.pending.clear();
            self.pending.push(bounds);
        }
    }

    /// Emits the pending rectangles, waiting first if the last emit was too recent.
    async fn flush(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        if let Some(last) = self.last_emit {
            let due = last + EMIT_INTERVAL;
            if due > Instant::now() {
                tokio::time::sleep_until(due).await;
            }
        }
        self.emit_pending();
    }

    fn emit_pending(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let dirty = std::mem::take(&mut self.pending);
        self.last_emit = Some(Instant::now());
        self.emitter.emit(SessionEvent::FrameUpdated { dirty });
    }
}

async fn read_rect_header<R>(input: &mut R) -> Result<(Rect, i32), VncError>
where
    R: AsyncRead + Unpin,
{
    let x = input.read_u16().await?;
    let y = input.read_u16().await?;
    let w = input.read_u16().await?;
    let h = input.read_u16().await?;
    let encoding = input.read_i32().await?;
    Ok((Rect { x, y, w, h }, encoding))
}

fn bounding_box(rects: &[Rect]) -> Rect {
    let mut left = u32::MAX;
    let mut top = u32::MAX;
    let mut right = 0u32;
    let mut bottom = 0u32;
    for r in rects {
        left = left.min(u32::from(r.x));
        top = top.min(u32::from(r.y));
        right = right.max(u32::from(r.x) + u32::from(r.w));
        bottom = bottom.max(u32::from(r.y) + u32::from(r.h));
    }
    Rect {
        x: u16::try_from(left).unwrap_or(0),
        y: u16::try_from(top).unwrap_or(0),
        w: u16::try_from(right.saturating_sub(left)).unwrap_or(0),
        h: u16::try_from(bottom.saturating_sub(top)).unwrap_or(0),
    }
}

/// Reads and drops `n` bytes without allocating them at once.
async fn discard<R>(input: &mut R, mut n: usize) -> Result<(), VncError>
where
    R: AsyncRead + Unpin,
{
    let mut buf = [0u8; 4096];
    while n > 0 {
        let take = n.min(buf.len());
        input.read_exact(&mut buf[..take]).await?;
        n -= take;
    }
    Ok(())
}
