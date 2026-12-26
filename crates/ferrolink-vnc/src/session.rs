//! Session driver: connect, handshake, then the reader and writer tasks next to the command loop.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use ferrolink_session::{
    DisconnectReason, Framebuffer, SecurityInfo, SessionCommand, SessionEvent,
};
use parking_lot::Mutex;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio::task::JoinHandle;

use crate::config::VncConfig;
use crate::emit::Emitter;
use crate::error::VncError;
use crate::handshake;
use crate::input::Input;
use crate::messages;
use crate::reader::Reader;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(30);
const WRITER_FLUSH: Duration = Duration::from_secs(1);

/// What the session task shares with the UI.
pub(crate) struct Link {
    /// Commands from the UI.
    pub(crate) commands: UnboundedReceiver<SessionCommand>,
    /// Events to the UI.
    pub(crate) emitter: Emitter,
    /// The framebuffer the UI reads.
    pub(crate) fb: Arc<Mutex<Framebuffer>>,
}

/// Mutable state of the command loop.
struct Commands {
    input: Input,
    clipboard: Arc<AtomicBool>,
}

#[derive(PartialEq, Eq)]
enum Flow {
    Continue,
    Stop,
}

/// Connects to the server and runs the session until it ends. Emits `Disconnected` last.
pub(crate) async fn run(cfg: VncConfig, link: Link) {
    link.emitter.emit(SessionEvent::Stage("tcp"));
    let connect = TcpStream::connect((cfg.host.as_str(), cfg.port));
    let stream = match tokio::time::timeout(CONNECT_TIMEOUT, connect).await {
        Ok(Ok(stream)) => stream,
        Ok(Err(error)) => return report(&link.emitter, VncError::Io(error)),
        Err(_) => return report(&link.emitter, VncError::Timeout("connection")),
    };
    if stream.set_nodelay(true).is_err() {
        tracing::warn!("vnc could not set TCP_NODELAY");
    }
    run_on(stream, &cfg, link).await;
}

fn report(emitter: &Emitter, error: VncError) {
    emitter.emit(SessionEvent::Disconnected(error.into_reason()));
}

/// Runs a session on an already connected stream. Emits `Disconnected` at the end.
pub(crate) async fn run_on<S>(stream: S, cfg: &VncConfig, mut link: Link)
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let reason = match session(stream, cfg, &mut link).await {
        Ok(reason) => reason,
        Err(error) => error.into_reason(),
    };
    link.emitter.emit(SessionEvent::Disconnected(reason));
}

async fn session<S>(
    stream: S,
    cfg: &VncConfig,
    link: &mut Link,
) -> Result<DisconnectReason, VncError>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    link.emitter.emit(SessionEvent::Stage("auth"));
    let mut io = BufReader::new(stream);
    let (label, init) = tokio::time::timeout(HANDSHAKE_TIMEOUT, handshake::run(&mut io, cfg))
        .await
        .map_err(|_| VncError::Timeout("handshake"))??;
    {
        let mut fb = link.fb.lock();
        *fb = Framebuffer::new(init.width, init.height);
    }
    link.emitter.emit(SessionEvent::Connected {
        security: SecurityInfo {
            tls: Default::default(),
            nla: false,
            auth: label.to_owned(),
            legacy: None,
        },
        width: init.width,
        height: init.height,
    });

    let (rd, wr) = tokio::io::split(io);
    let (out, out_rx) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
    let mut writer = tokio::spawn(write_loop(wr, out_rx));
    let clipboard = Arc::new(AtomicBool::new(false));
    let reader = Reader::new(
        Arc::clone(&link.fb),
        link.emitter.clone(),
        out.clone(),
        Arc::clone(&clipboard),
    );
    let full = ferrolink_session::Rect {
        x: 0,
        y: 0,
        w: init.width,
        h: init.height,
    };
    queue(&out, messages::set_pixel_format())?;
    queue(&out, messages::set_encodings(&messages::ENCODINGS))?;
    queue(&out, messages::update_request(false, full).to_vec())?;
    let mut reader_task = tokio::spawn(reader.run(rd));
    let mut commands = Commands {
        input: Input::new(cfg.keys),
        clipboard,
    };
    let outcome = command_loop(link, &mut commands, &out, &mut reader_task, &mut writer).await;

    // Shut down: the reader stops, the writer flushes what is queued and then ends.
    reader_task.abort();
    drop(out);
    if tokio::time::timeout(WRITER_FLUSH, &mut writer)
        .await
        .is_err()
    {
        writer.abort();
    }
    outcome
}

async fn command_loop(
    link: &mut Link,
    state: &mut Commands,
    out: &UnboundedSender<Vec<u8>>,
    reader: &mut JoinHandle<VncError>,
    writer: &mut JoinHandle<io::Result<()>>,
) -> Result<DisconnectReason, VncError> {
    loop {
        tokio::select! {
            command = link.commands.recv() => {
                let Some(command) = command else {
                    release_all(state, out);
                    return Ok(DisconnectReason::User);
                };
                if handle(command, state, out) == Flow::Stop {
                    return Ok(DisconnectReason::User);
                }
            }
            ended = &mut *reader => {
                return Err(ended.unwrap_or_else(|_| {
                    VncError::Io(io::Error::other("the reader task failed"))
                }));
            }
            ended = &mut *writer => {
                return Err(match ended {
                    Ok(Ok(())) => VncError::Io(io::Error::new(
                        io::ErrorKind::BrokenPipe,
                        "the writer has stopped",
                    )),
                    Ok(Err(error)) => VncError::Io(error),
                    Err(_) => VncError::Io(io::Error::other("the writer task failed")),
                });
            }
        }
    }
}

/// Applies one UI command. Commands that the VNC protocol does not offer are ignored.
fn handle(command: SessionCommand, state: &mut Commands, out: &UnboundedSender<Vec<u8>>) -> Flow {
    match command {
        SessionCommand::Input(events) => {
            let mut buf = Vec::new();
            for event in events {
                state.input.event(event, &mut buf);
            }
            send(out, buf);
        }
        SessionCommand::ClipboardLocalText(text) => {
            if state.clipboard.load(Ordering::Relaxed) {
                match messages::client_cut_text(&text) {
                    Some(bytes) => send(out, bytes),
                    None => tracing::warn!("vnc clipboard text is too large, not sent"),
                }
            }
        }
        SessionCommand::SetClipboardEnabled(on) => state.clipboard.store(on, Ordering::Relaxed),
        SessionCommand::SendCtrlAltDel => {
            let mut buf = Vec::new();
            state.input.ctrl_alt_del(&mut buf);
            send(out, buf);
        }
        SessionCommand::Resize { .. } | SessionCommand::CertDecision(_) => {}
        SessionCommand::Disconnect => {
            release_all(state, out);
            return Flow::Stop;
        }
    }
    Flow::Continue
}

fn release_all(state: &mut Commands, out: &UnboundedSender<Vec<u8>>) {
    let mut buf = Vec::new();
    state.input.release_all(&mut buf);
    send(out, buf);
}

fn send(out: &UnboundedSender<Vec<u8>>, bytes: Vec<u8>) {
    if !bytes.is_empty() {
        // A closed channel means the writer ended; the command loop reports that.
        let _ = out.send(bytes);
    }
}

fn queue(out: &UnboundedSender<Vec<u8>>, bytes: Vec<u8>) -> Result<(), VncError> {
    out.send(bytes).map_err(|_| {
        VncError::Io(io::Error::new(
            io::ErrorKind::BrokenPipe,
            "the writer has stopped",
        ))
    })
}

async fn write_loop<W>(mut wr: W, mut rx: UnboundedReceiver<Vec<u8>>) -> io::Result<()>
where
    W: AsyncWrite + Unpin,
{
    while let Some(bytes) = rx.recv().await {
        wr.write_all(&bytes).await?;
    }
    wr.flush().await
}
