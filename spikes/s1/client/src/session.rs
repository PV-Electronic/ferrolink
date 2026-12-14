//! The active stage loop: graphics to RGBA, pointer, input, clipboard, resize, reactivation,
//! graceful shutdown.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use ironrdp_cliprdr::backend::{ClipboardMessage, CliprdrBackend};
use ironrdp_cliprdr::CliprdrClient;
use ironrdp_connector::connection_activation::{
    ConnectionActivationFactory, ConnectionActivationState,
};
use ironrdp_connector::{ConnectionResult, DesktopSize};
use ironrdp_core::WriteBuf;
use ironrdp_graphics::image_processing::PixelFormat;
use ironrdp_pdu::geometry::{InclusiveRectangle, Rectangle as _};
use ironrdp_pdu::input::fast_path::FastPathInputEvent;
use ironrdp_pdu::rdp::autodetect::AutoDetectRequest;
use ironrdp_session::image::DecodedImage;
use ironrdp_session::{ActiveStage, ActiveStageBuilder, ActiveStageOutput};
use ironrdp_tokio::{single_sequence_step_read, split_tokio_framed, FramedWrite as _, TokioFramed};
use parking_lot::Mutex;
use tokio::io::{ReadHalf, WriteHalf};
use tokio::net::TcpStream;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio::time::Instant;
use tokio_rustls::client::TlsStream;

use crate::clipboard::{self, ClipAction, ClipEvent, ClipboardState};
use crate::connect::{Framed, Settings};
use crate::input::{InputEvent, InputState};
use crate::resize;

type Reader = TokioFramed<ReadHalf<TlsStream<TcpStream>>>;
type Writer = TokioFramed<WriteHalf<TlsStream<TcpStream>>>;

/// Subset of contract C8 `SessionCommand`.
pub enum Command {
    Input(Vec<InputEvent>),
    Resize {
        width: u16,
        height: u16,
        scale_percent: u16,
    },
    SendCtrlAltDel,
    ClipboardLocalText(String),
    SetClipboardEnabled(bool),
    Disconnect,
}

/// Variant name only: the payload is typed or clipboard data and must never be logged.
impl fmt::Debug for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Input(_) => "Input",
            Self::Resize { .. } => "Resize",
            Self::SendCtrlAltDel => "SendCtrlAltDel",
            Self::ClipboardLocalText(_) => "ClipboardLocalText",
            Self::SetClipboardEnabled(_) => "SetClipboardEnabled",
            Self::Disconnect => "Disconnect",
        })
    }
}

/// Contract C8 `Rect` (x, y, w, h).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
}

/// Contract C8 `Framebuffer`: RGBA8, row-major.
pub struct Framebuffer {
    pub width: u16,
    pub height: u16,
    pub pixels: Vec<u8>,
}

impl Framebuffer {
    pub fn new(width: u16, height: u16) -> Self {
        let len = usize::from(width) * usize::from(height) * 4;
        Self {
            width,
            height,
            pixels: vec![0; len],
        }
    }

    /// Copies one region of an image of the same size.
    pub fn copy_region(&mut self, image: &DecodedImage, r: Rect) {
        if image.width() != self.width || image.height() != self.height {
            return;
        }
        let stride = usize::from(self.width) * 4;
        let row = usize::from(r.w) * 4;
        for y in usize::from(r.y)..usize::from(r.y) + usize::from(r.h) {
            let start = y * stride + usize::from(r.x) * 4;
            let src = &image.data()[start..start + row];
            let dst = &mut self.pixels[start..start + row];
            dst.copy_from_slice(src);
            // Bitmap updates leave alpha undefined; the UI blends with it.
            dst.iter_mut().skip(3).step_by(4).for_each(|a| *a = 0xFF);
        }
    }
}

/// Subset of contract C8 `SessionEvent`.
pub enum Event {
    FrameUpdated(Vec<Rect>),
    Resized(u16, u16),
    PointerShape {
        width: u16,
        height: u16,
        hotspot: (u16, u16),
        rgba: Vec<u8>,
    },
    PointerHidden,
    PointerDefault,
    RemoteClipboardText(String),
    Rtt(Duration),
    /// The display control channel received the server capabilities.
    ResizeAvailable,
    Disconnected(String),
}

/// Variant name only: the payload is typed or clipboard data and must never be logged.
impl fmt::Debug for Event {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::FrameUpdated(_) => "FrameUpdated",
            Self::Resized(..) => "Resized",
            Self::PointerShape { .. } => "PointerShape",
            Self::PointerHidden => "PointerHidden",
            Self::PointerDefault => "PointerDefault",
            Self::RemoteClipboardText(_) => "RemoteClipboardText",
            Self::Rtt(_) => "Rtt",
            Self::ResizeAvailable => "ResizeAvailable",
            Self::Disconnected(_) => "Disconnected",
        })
    }
}

/// Sends an event and wakes the UI.
#[derive(Clone)]
pub struct Emitter {
    pub events: UnboundedSender<Event>,
    pub wake: Arc<dyn Fn() + Send + Sync>,
}

impl Emitter {
    fn emit(&self, event: Event) {
        // The receiver is gone only when the UI is closing.
        let _ = self.events.send(event);
        (self.wake)();
    }
}

/// The clipboard backend (for `connect`) plus the queue the loop drains.
pub fn clipboard_pair(
    cfg: &Settings,
) -> (
    Option<Box<dyn CliprdrBackend>>,
    UnboundedReceiver<ClipEvent>,
) {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    (clipboard::backend(cfg, tx), rx)
}

struct Session {
    stage: ActiveStage,
    image: DecodedImage,
    framebuffer: Arc<Mutex<Framebuffer>>,
    input: InputState,
    activation: ConnectionActivationFactory,
    out: Emitter,
    clipboard: ClipboardState,
    resizer: resize::Resizer,
    resize_announced: bool,
}

/// Runs until the server or the user ends the session.
pub async fn run(
    result: ConnectionResult,
    framed: Framed,
    framebuffer: Arc<Mutex<Framebuffer>>,
    mut commands: UnboundedReceiver<Command>,
    mut clip_events: UnboundedReceiver<ClipEvent>,
    out: Emitter,
) {
    let size = result.desktop_size;
    *framebuffer.lock() = Framebuffer::new(size.width, size.height);
    let mut session = Session {
        image: DecodedImage::new(PixelFormat::RgbA32, size.width, size.height),
        activation: result.activation_factory,
        stage: ActiveStageBuilder {
            static_channels: result.static_channels,
            user_channel_id: result.user_channel_id,
            io_channel_id: result.io_channel_id,
            message_channel_id: result.message_channel_id,
            share_id: result.share_id,
            compression_type: result.compression_type,
            enable_server_pointer: result.enable_server_pointer,
            pointer_software_rendering: result.pointer_software_rendering,
        }
        .build(),
        framebuffer,
        input: InputState::default(),
        out: out.clone(),
        clipboard: Default::default(),
        resizer: Default::default(),
        resize_announced: false,
    };
    session.resizer.applied(size.width, size.height);
    let (mut reader, mut writer) = split_tokio_framed(framed);
    let mut timeouts = tokio::time::interval(Duration::from_secs(5));
    let mut resize_tick = tokio::time::interval(Duration::from_millis(100));

    let reason = loop {
        let step = tokio::select! {
            pdu = reader.read_pdu() => match pdu {
                Ok((action, frame)) => {
                    let at = reader.last_read_at();
                    match session.stage.process(&mut session.image, action, &frame, at) {
                        Ok(outputs) => session.handle(outputs, &mut reader, &mut writer).await,
                        Err(e) => Err(anyhow::anyhow!("protocol: {}", e.report())),
                    }
                }
                Err(e) => Err(anyhow::anyhow!("network: {e}")),
            },
            command = commands.recv() => {
                let command = command.unwrap_or(Command::Disconnect);
                session.command(command, &mut reader, &mut writer).await
            }
            Some(event) = clip_events.recv() => {
                session.clipboard(event, &mut writer).await
            }
            _ = timeouts.tick() => session.drive_timeouts(&mut writer).await,
            // `flush_resize` runs below after every step.
            _ = resize_tick.tick() => Ok(None),
        };
        let step = match step {
            Ok(None) => session.flush_resize(&mut writer).await.map(|()| None),
            other => other,
        };
        match step {
            Ok(None) => {}
            Ok(Some(reason)) => break reason,
            Err(error) => break format!("{error:#}"),
        }
    };
    out.emit(Event::Disconnected(reason));
}

impl Session {
    async fn handle(
        &mut self,
        outputs: Vec<ActiveStageOutput>,
        reader: &mut Reader,
        writer: &mut Writer,
    ) -> anyhow::Result<Option<String>> {
        // `take_damage_regions` is exact; `GraphicsUpdate` carries only the bounding box.
        let mut damage = self.stage.take_damage_regions();
        for output in outputs {
            match output {
                ActiveStageOutput::ResponseFrame(frame) => write(writer, &frame).await?,
                ActiveStageOutput::GraphicsUpdate(region) => {
                    if damage.is_empty() {
                        damage.push(region);
                    }
                    self.publish(std::mem::take(&mut damage));
                }
                ActiveStageOutput::PointerDefault => self.out.emit(Event::PointerDefault),
                ActiveStageOutput::PointerHidden => self.out.emit(Event::PointerHidden),
                ActiveStageOutput::PointerBitmap(p) => self.out.emit(Event::PointerShape {
                    width: p.width,
                    height: p.height,
                    hotspot: (p.hotspot_x, p.hotspot_y),
                    rgba: p.bitmap_data.clone(),
                }),
                ActiveStageOutput::AutoDetect(
                    AutoDetectRequest::NetworkCharacteristicsResult { average_rtt_ms, .. },
                ) => {
                    let rtt = Duration::from_millis(u64::from(average_rtt_ms));
                    self.out.emit(Event::Rtt(rtt));
                }
                ActiveStageOutput::DeactivateAll => self.reactivate(reader, writer).await?,
                ActiveStageOutput::Terminate(reason) => return Ok(Some(reason.description())),
                // No `?output`: it can carry logon and reconnect data.
                _ => tracing::debug!("ignored output"),
            }
        }
        Ok(None)
    }

    fn publish(&mut self, regions: Vec<InclusiveRectangle>) {
        let rects: Vec<Rect> = regions
            .iter()
            .map(|r| Rect {
                x: r.left,
                y: r.top,
                w: r.width(),
                h: r.height(),
            })
            .collect();
        {
            let mut fb = self.framebuffer.lock();
            for r in &rects {
                fb.copy_region(&self.image, *r);
            }
        } // never held across .await
        self.out.emit(Event::FrameUpdated(rects));
    }

    /// Deactivation-Reactivation: the server changed the desktop size.
    async fn reactivate(&mut self, reader: &mut Reader, writer: &mut Writer) -> anyhow::Result<()> {
        let mut sequence = self.activation.create();
        let mut buf = WriteBuf::new();
        loop {
            let written = single_sequence_step_read(reader, &mut sequence, &mut buf).await?;
            if written.size().is_some() {
                write(writer, buf.filled()).await?;
            }
            if let ConnectionActivationState::Finalized {
                desktop_size,
                share_id,
                enable_server_pointer,
                pointer_software_rendering,
                static_channel_chunk_size,
                ..
            } = sequence.connection_activation_state()
            {
                anyhow::ensure!(
                    self.stage.reactivate(
                        sequence.io_channel_id(),
                        sequence.user_channel_id(),
                        share_id,
                        enable_server_pointer,
                        pointer_software_rendering,
                        static_channel_chunk_size,
                    ),
                    "invalid static channel chunk size"
                );
                self.resized(desktop_size);
                return Ok(());
            }
        }
    }

    fn resized(&mut self, size: DesktopSize) {
        self.image = DecodedImage::new(PixelFormat::RgbA32, size.width, size.height);
        *self.framebuffer.lock() = Framebuffer::new(size.width, size.height);
        self.resizer.applied(size.width, size.height);
        self.out.emit(Event::Resized(size.width, size.height));
    }

    async fn command(
        &mut self,
        command: Command,
        reader: &mut Reader,
        writer: &mut Writer,
    ) -> anyhow::Result<Option<String>> {
        let events = match command {
            Command::Input(events) => self.input.encode(events),
            Command::SendCtrlAltDel => self.input.ctrl_alt_del(),
            Command::Resize {
                width,
                height,
                scale_percent,
            } => {
                self.resizer
                    .request(width, height, scale_percent, Instant::now());
                return Ok(None);
            }
            Command::ClipboardLocalText(text) => {
                if let Some(message) = self.clipboard.on_local_text(text) {
                    self.send_clipboard(message, writer).await?;
                }
                return Ok(None);
            }
            Command::SetClipboardEnabled(enabled) => {
                self.clipboard.set_enabled(enabled);
                return Ok(None);
            }
            Command::Disconnect => {
                let outputs = self
                    .stage
                    .graceful_shutdown()
                    .map_err(|e| anyhow::anyhow!("shutdown: {}", e.report()))?;
                self.handle(outputs, reader, writer).await?;
                // Do not wait for the server: the user is closing the window.
                return Ok(Some("user".to_owned()));
            }
        };
        self.send_input(events, reader, writer).await?;
        Ok(None)
    }

    async fn send_input(
        &mut self,
        events: Vec<FastPathInputEvent>,
        reader: &mut Reader,
        writer: &mut Writer,
    ) -> anyhow::Result<()> {
        let outputs = self
            .stage
            .process_fastpath_input(&mut self.image, &events)
            .map_err(|e| anyhow::anyhow!("input: {}", e.report()))?;
        self.handle(outputs, reader, writer).await?;
        Ok(())
    }

    async fn clipboard(
        &mut self,
        event: ClipEvent,
        writer: &mut Writer,
    ) -> anyhow::Result<Option<String>> {
        match self.clipboard.on_event(event) {
            ClipAction::Nothing => {}
            ClipAction::Send(message) => self.send_clipboard(message, writer).await?,
            ClipAction::Emit(text) => self.out.emit(Event::RemoteClipboardText(text)),
        }
        Ok(None)
    }

    async fn send_clipboard(
        &mut self,
        message: ClipboardMessage,
        writer: &mut Writer,
    ) -> anyhow::Result<()> {
        let Some(cliprdr) = self.stage.get_svc_processor_mut::<CliprdrClient>() else {
            return Ok(());
        };
        let messages = match message {
            ClipboardMessage::SendInitiateCopy(formats) => cliprdr.initiate_copy(&formats),
            ClipboardMessage::SendFormatData(data) => cliprdr.submit_format_data(data),
            ClipboardMessage::SendInitiatePaste(format) => cliprdr.initiate_paste(format),
            _ => return Ok(()),
        };
        match messages {
            Ok(messages) => {
                let frame = self
                    .stage
                    .process_svc_processor_messages(messages)
                    .map_err(|e| anyhow::anyhow!("clipboard: {}", e.report()))?;
                write(writer, &frame).await?;
            }
            // Not ready yet, for example. A clipboard error must not end the session.
            Err(error) => tracing::warn!(%error, "clipboard message dropped"),
        }
        Ok(())
    }

    async fn drive_timeouts(&mut self, writer: &mut Writer) -> anyhow::Result<Option<String>> {
        if let Some(cliprdr) = self.stage.get_svc_processor_mut::<CliprdrClient>() {
            let messages = cliprdr.drive_timeouts()?;
            let frame = self
                .stage
                .process_svc_processor_messages(messages)
                .map_err(|e| anyhow::anyhow!("clipboard: {}", e.report()))?;
            write(writer, &frame).await?;
        }
        Ok(None)
    }

    /// Sends the pending resize once display control is ready.
    async fn flush_resize(&mut self, writer: &mut Writer) -> anyhow::Result<()> {
        if self.stage.display_control_ready() != Some(true) {
            return Ok(());
        }
        if !std::mem::replace(&mut self.resize_announced, true) {
            self.out.emit(Event::ResizeAvailable);
        }
        let Some((width, height, scale)) = self.resizer.poll(Instant::now()) else {
            return Ok(());
        };
        if let Some(frame) = resize::encode(&mut self.stage, width, height, scale) {
            let frame = frame.map_err(|e| anyhow::anyhow!("resize: {}", e.report()))?;
            write(writer, &frame).await?;
        }
        Ok(())
    }
}

async fn write(writer: &mut Writer, frame: &[u8]) -> anyhow::Result<()> {
    if !frame.is_empty() {
        writer.write_all(frame).await?;
    }
    Ok(())
}
