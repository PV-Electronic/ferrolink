//! Owned by T-020: active stage loop and command dispatch.
//!
//! Logging rules: never format `SessionCommand`, `InputEvent`, `FastPathInputEvent`,
//! `ClipboardMessage` or `ActiveStageOutput` (they hold typed keys, clipboard text or logon
//! data). Hook calls log their own name only.

use std::sync::Arc;
use std::time::Duration;

use ironrdp_cliprdr::backend::ClipboardMessage;
use ironrdp_cliprdr::CliprdrClient;
use ironrdp_connector::connection_activation::{
    ConnectionActivationFactory, ConnectionActivationState,
};
use ironrdp_connector::DesktopSize;
use ironrdp_core::{MonotonicInstant, WriteBuf};
use ironrdp_displaycontrol::pdu::MonitorLayoutEntry;
use ironrdp_graphics::image_processing::PixelFormat;
use ironrdp_pdu::geometry::{InclusiveRectangle, Rectangle as _};
use ironrdp_pdu::input::fast_path::FastPathInputEvent;
use ironrdp_pdu::rdp::autodetect::AutoDetectRequest;
use ironrdp_session::image::DecodedImage;
use ironrdp_session::{
    ActiveStage, ActiveStageBuilder, ActiveStageOutput, GracefulDisconnectReason,
};
use ironrdp_tokio::{
    single_sequence_step_read, FramedWrite as _, MovableTokioFramed as TokioFramed,
};
use parking_lot::Mutex;
use tokio::io::{AsyncWriteExt as _, ReadHalf, WriteHalf};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::time::{sleep_until, Instant};

use crate::api::{
    DisconnectReason, Framebuffer, InputEvent, Rect, SessionCommand, SessionConfig, SessionEvent,
};
use crate::clipboard::{ClipAction, ClipEvent, ClipboardState};
use crate::connect::{self, BoxStream, Commands, Established};
use crate::framebuffer::DirtyRects;
use crate::input::InputState;
use crate::resize::Resizer;

type Reader = TokioFramed<ReadHalf<BoxStream>>;
type Writer = TokioFramed<WriteHalf<BoxStream>>;

/// `Ok(None)`: go on. `Ok(Some(reason))` and `Err(reason)`: the session ends.
type Step = Result<Option<DisconnectReason>, DisconnectReason>;

/// Interval of the clipboard timeout check.
const TIMEOUT_TICK: Duration = Duration::from_secs(5);
/// Interval at which a pending resize request is looked at.
const RESIZE_TICK: Duration = Duration::from_millis(100);

/// Sends events to the UI and wakes it up.
#[derive(Clone)]
pub(crate) struct Emitter {
    events: crossbeam_channel::Sender<SessionEvent>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Emitter {
    /// An emitter for `events` that calls `wake` after every event.
    pub(crate) fn new(
        events: crossbeam_channel::Sender<SessionEvent>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        Self { events, wake }
    }

    /// Sends the event, then wakes the UI.
    pub(crate) fn emit(&self, event: SessionEvent) {
        // The receiver is gone only when the UI is closing.
        let _ = self.events.send(event);
        (self.wake)();
    }
}

/// The session task: connect, run the active stage, report the end.
pub(crate) async fn run(
    cfg: SessionConfig,
    commands: UnboundedReceiver<SessionCommand>,
    out: Emitter,
    framebuffer: Arc<Mutex<Framebuffer>>,
) {
    let mut cmds = Commands {
        rx: commands,
        early_resize: None,
    };
    let reason = match connect::connect(Arc::new(cfg), &mut cmds, out.clone()).await {
        Ok(established) => active(established, cmds, &out, framebuffer).await,
        Err(reason) => reason,
    };
    out.emit(SessionEvent::Disconnected(reason));
}

/// Runs the active stage and cleans up. Returns why it ended.
async fn active(
    established: Established,
    mut cmds: Commands,
    out: &Emitter,
    framebuffer: Arc<Mutex<Framebuffer>>,
) -> DisconnectReason {
    let Established {
        result,
        framed,
        security,
        clip_rx,
        legacy,
        pump,
    } = established;
    let size = result.desktop_size;
    *framebuffer.lock() = Framebuffer::new(size.width, size.height);
    out.emit(SessionEvent::Connected {
        security,
        width: size.width,
        height: size.height,
    });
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
        clipboard: ClipboardState::default(),
        resizer: Resizer::default(),
        dirty: DirtyRects::default(),
        resize_announced: false,
    };
    session.resizer.applied(size.width, size.height);
    if let Some((width, height, scale)) = cmds.early_resize.take() {
        session
            .resizer
            .request(width, height, scale, Instant::now());
    }
    let (mut reader, mut writer) = split(framed);
    let reason = session
        .run_loop(&mut reader, &mut writer, &mut cmds.rx, clip_rx)
        .await;
    drop(reader);
    // Close our side: the server and, on the legacy path, the pump see the end of the stream.
    let mut half = writer.into_inner_no_leftover();
    let _ = tokio::time::timeout(Duration::from_secs(1), half.shutdown()).await;
    drop(half);
    let reason = match &legacy {
        Some(handle) => connect::with_legacy_failure(reason, handle),
        None => reason,
    };
    if let Some(mut pump) = pump {
        let _ = tokio::time::timeout(Duration::from_secs(1), &mut pump).await;
        pump.abort();
    }
    reason
}

struct Session {
    stage: ActiveStage,
    image: DecodedImage,
    framebuffer: Arc<Mutex<Framebuffer>>,
    input: InputState,
    activation: ConnectionActivationFactory,
    out: Emitter,
    clipboard: ClipboardState,
    resizer: Resizer,
    dirty: DirtyRects,
    resize_announced: bool,
}

impl Session {
    /// Runs until the server or the user ends the session.
    async fn run_loop(
        &mut self,
        reader: &mut Reader,
        writer: &mut Writer,
        commands: &mut UnboundedReceiver<SessionCommand>,
        mut clip_events: UnboundedReceiver<ClipEvent>,
    ) -> DisconnectReason {
        let mut timeouts = tokio::time::interval(TIMEOUT_TICK);
        let mut resize_tick = tokio::time::interval(RESIZE_TICK);
        loop {
            let flush_at = self.dirty.deadline();
            let step = tokio::select! {
                pdu = reader.read_pdu() => match pdu {
                    Ok((action, frame)) => {
                        let at = reader.last_read_at();
                        self.on_frame(action, &frame, at, reader, writer).await
                    }
                    Err(error) => Err(read_error(error)),
                },
                command = commands.recv() => {
                    // The UI dropped its handle: same as a disconnect.
                    let command = command.unwrap_or(SessionCommand::Disconnect);
                    self.handle_command(command, reader, writer).await
                }
                Some(event) = clip_events.recv() => self.on_clipboard(event, writer).await,
                _ = timeouts.tick() => self.drive_timeouts(writer).await,
                // The resize check runs below after every step.
                _ = resize_tick.tick() => Ok(None),
                _ = sleep_until(flush_at.unwrap_or_else(Instant::now)), if flush_at.is_some() => Ok(None),
            };
            let step = match step {
                Ok(None) => self.after_step(writer).await,
                other => other,
            };
            match step {
                Ok(None) => {}
                Ok(Some(reason)) | Err(reason) => return reason,
            }
        }
    }

    /// Runs after every loop iteration: emit dirty rectangles, send a pending resize.
    async fn after_step(&mut self, writer: &mut Writer) -> Step {
        if let Some(rects) = self.dirty.take(Instant::now()) {
            self.out.emit(SessionEvent::FrameUpdated { dirty: rects });
        }
        self.flush_resize(writer).await?;
        Ok(None)
    }

    async fn on_frame(
        &mut self,
        action: ironrdp_pdu::Action,
        frame: &[u8],
        at: Option<MonotonicInstant>,
        reader: &mut Reader,
        writer: &mut Writer,
    ) -> Step {
        let outputs = self
            .stage
            .process(&mut self.image, action, frame, at)
            .map_err(|e| DisconnectReason::Protocol(e.report().to_string()))?;
        self.handle_outputs(outputs, reader, writer).await
    }

    async fn handle_outputs(
        &mut self,
        outputs: Vec<ActiveStageOutput>,
        reader: &mut Reader,
        writer: &mut Writer,
    ) -> Step {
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
                ActiveStageOutput::PointerDefault => self.out.emit(SessionEvent::PointerDefault),
                ActiveStageOutput::PointerHidden => self.out.emit(SessionEvent::PointerHidden),
                ActiveStageOutput::PointerBitmap(p) => self.out.emit(SessionEvent::PointerShape {
                    width: p.width,
                    height: p.height,
                    hotspot: (p.hotspot_x, p.hotspot_y),
                    rgba: p.bitmap_data.clone(),
                }),
                ActiveStageOutput::AutoDetect(
                    AutoDetectRequest::NetworkCharacteristicsResult { average_rtt_ms, .. },
                ) => {
                    let rtt = Duration::from_millis(u64::from(average_rtt_ms));
                    self.out.emit(SessionEvent::Rtt(rtt));
                }
                ActiveStageOutput::DeactivateAll => self.reactivate(reader, writer).await?,
                ActiveStageOutput::Terminate(reason) => return Ok(Some(terminated(&reason))),
                // No `?output`: it can carry logon and reconnect data.
                _ => tracing::debug!("ignored output"),
            }
        }
        Ok(None)
    }

    /// Copies the damaged regions into the shared framebuffer and queues them for the UI.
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
                fb.copy_region_rgba(
                    self.image.data(),
                    self.image.width(),
                    self.image.height(),
                    *r,
                );
            }
        } // never held across .await
        self.dirty.add(rects);
    }

    /// Deactivation-Reactivation: the server changed the desktop size.
    async fn reactivate(
        &mut self,
        reader: &mut Reader,
        writer: &mut Writer,
    ) -> Result<(), DisconnectReason> {
        let mut sequence = self.activation.create();
        let mut buf = WriteBuf::new();
        loop {
            let written = single_sequence_step_read(reader, &mut sequence, &mut buf)
                .await
                .map_err(|e| connect::map_connector(&e))?;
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
                if !self.stage.reactivate(
                    sequence.io_channel_id(),
                    sequence.user_channel_id(),
                    share_id,
                    enable_server_pointer,
                    pointer_software_rendering,
                    static_channel_chunk_size,
                ) {
                    return Err(DisconnectReason::Protocol(
                        "invalid static channel chunk size".to_owned(),
                    ));
                }
                self.resized(desktop_size);
                return Ok(());
            }
        }
    }

    fn resized(&mut self, size: DesktopSize) {
        self.image = DecodedImage::new(PixelFormat::RgbA32, size.width, size.height);
        *self.framebuffer.lock() = Framebuffer::new(size.width, size.height);
        self.dirty.clear();
        self.resizer.applied(size.width, size.height);
        self.out.emit(SessionEvent::Resized {
            width: size.width,
            height: size.height,
        });
    }

    /// Dispatches every `SessionCommand` to its hook (Contract C8b).
    async fn handle_command(
        &mut self,
        command: SessionCommand,
        reader: &mut Reader,
        writer: &mut Writer,
    ) -> Step {
        let events = match command {
            SessionCommand::Input(events) => self.encode_input(events),
            SessionCommand::SendCtrlAltDel => self.input.ctrl_alt_del(),
            SessionCommand::Resize {
                width,
                height,
                scale_percent,
            } => {
                self.resizer
                    .request(width, height, scale_percent, Instant::now());
                return Ok(None);
            }
            SessionCommand::ClipboardLocalText(text) => {
                if let Some(message) = self.clipboard.on_local_text(text) {
                    self.send_clipboard(message, writer).await?;
                }
                return Ok(None);
            }
            SessionCommand::SetClipboardEnabled(enabled) => {
                if let Some(message) = self.clipboard.set_enabled(enabled) {
                    self.send_clipboard(message, writer).await?;
                }
                return Ok(None);
            }
            SessionCommand::CertDecision(_) => {
                tracing::debug!("certificate decision ignored: the session is already active");
                return Ok(None);
            }
            SessionCommand::Disconnect => {
                let outputs = self
                    .stage
                    .graceful_shutdown()
                    .map_err(|e| DisconnectReason::Protocol(e.report().to_string()))?;
                self.handle_outputs(outputs, reader, writer).await?;
                // Do not wait for the server: the user is closing the window.
                return Ok(Some(DisconnectReason::User));
            }
        };
        self.send_input(events, reader, writer).await
    }

    /// `ReleaseAllKeys` goes to `InputState::release_all`, everything else to `encode`.
    fn encode_input(&mut self, events: Vec<InputEvent>) -> Vec<FastPathInputEvent> {
        let mut out = Vec::new();
        let mut batch = Vec::new();
        for event in events {
            if matches!(event, InputEvent::ReleaseAllKeys) {
                if !batch.is_empty() {
                    out.extend(self.input.encode(std::mem::take(&mut batch)));
                }
                out.extend(self.input.release_all());
            } else {
                batch.push(event);
            }
        }
        if !batch.is_empty() {
            out.extend(self.input.encode(batch));
        }
        out
    }

    async fn send_input(
        &mut self,
        events: Vec<FastPathInputEvent>,
        reader: &mut Reader,
        writer: &mut Writer,
    ) -> Step {
        if events.is_empty() {
            return Ok(None);
        }
        let outputs = self
            .stage
            .process_fastpath_input(&mut self.image, &events)
            .map_err(|e| DisconnectReason::Protocol(e.report().to_string()))?;
        self.handle_outputs(outputs, reader, writer).await
    }

    async fn on_clipboard(&mut self, event: ClipEvent, writer: &mut Writer) -> Step {
        match self.clipboard.on_event(event) {
            ClipAction::Nothing => {}
            ClipAction::Send(message) => self.send_clipboard(message, writer).await?,
            ClipAction::Emit(text) => self.out.emit(SessionEvent::RemoteClipboardText(text)),
        }
        Ok(None)
    }

    async fn send_clipboard(
        &mut self,
        message: ClipboardMessage,
        writer: &mut Writer,
    ) -> Result<(), DisconnectReason> {
        let Some(cliprdr) = self.stage.get_svc_processor_mut::<CliprdrClient>() else {
            return Ok(());
        };
        let messages = match message {
            ClipboardMessage::SendInitiateCopy(formats) => cliprdr.initiate_copy(&formats),
            ClipboardMessage::SendFormatData(data) => cliprdr.submit_format_data(data),
            ClipboardMessage::SendInitiatePaste(format) => cliprdr.initiate_paste(format),
            _ => return Ok(()),
        };
        // Not ready yet, for example. A clipboard error must not end the session.
        let Ok(messages) = messages else {
            tracing::warn!("clipboard message dropped");
            return Ok(());
        };
        let frame = self
            .stage
            .process_svc_processor_messages(messages)
            .map_err(|e| DisconnectReason::Protocol(e.report().to_string()))?;
        write(writer, &frame).await
    }

    async fn drive_timeouts(&mut self, writer: &mut Writer) -> Step {
        let Some(cliprdr) = self.stage.get_svc_processor_mut::<CliprdrClient>() else {
            return Ok(None);
        };
        let Ok(messages) = cliprdr.drive_timeouts() else {
            tracing::warn!("clipboard timeout check failed");
            return Ok(None);
        };
        let frame = self
            .stage
            .process_svc_processor_messages(messages)
            .map_err(|e| DisconnectReason::Protocol(e.report().to_string()))?;
        write(writer, &frame).await?;
        Ok(None)
    }

    /// Sends the pending resize once display control is ready; announces it the first time.
    async fn flush_resize(&mut self, writer: &mut Writer) -> Result<(), DisconnectReason> {
        if self.stage.display_control_ready() != Some(true) {
            return Ok(());
        }
        if !std::mem::replace(&mut self.resize_announced, true) {
            self.out.emit(SessionEvent::ResizeAvailable);
        }
        let Some((width, height, scale)) = self.resizer.poll(Instant::now()) else {
            return Ok(());
        };
        let (width, height) =
            MonitorLayoutEntry::adjust_display_size(u32::from(width), u32::from(height));
        // `encode_resize` derives the device scale factor from the desktop scale factor.
        if let Some(frame) = self
            .stage
            .encode_resize(width, height, Some(u32::from(scale)), None)
        {
            let frame = frame.map_err(|e| DisconnectReason::Protocol(e.report().to_string()))?;
            write(writer, &frame).await?;
        }
        Ok(())
    }
}

/// Splits the framed stream into a reading and a writing half; bytes already read stay with
/// the reader.
fn split(framed: connect::Framed) -> (Reader, Writer) {
    let (stream, leftover) = framed.into_inner();
    let (read_half, write_half) = tokio::io::split(stream);
    (
        TokioFramed::new_with_leftover(read_half, leftover),
        TokioFramed::new(write_half),
    )
}

/// A read error of the active stage: a clean end of stream is the server hanging up.
fn read_error(error: std::io::Error) -> DisconnectReason {
    if error.kind() == std::io::ErrorKind::UnexpectedEof {
        DisconnectReason::ServerClosed("the server closed the connection".to_owned())
    } else {
        DisconnectReason::Network(error.to_string())
    }
}

/// Maps the server's termination notice. A user-initiated one that we did not ask for means the
/// remote user logged off.
fn terminated(reason: &GracefulDisconnectReason) -> DisconnectReason {
    match reason {
        GracefulDisconnectReason::UserInitiated => DisconnectReason::Logoff,
        other => DisconnectReason::ServerClosed(other.description()),
    }
}

async fn write(writer: &mut Writer, frame: &[u8]) -> Result<(), DisconnectReason> {
    if frame.is_empty() {
        return Ok(());
    }
    writer
        .write_all(frame)
        .await
        .map_err(|e| DisconnectReason::Network(e.to_string()))
}
