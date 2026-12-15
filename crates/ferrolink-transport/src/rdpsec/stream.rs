//! Runs the security layer between a socket and the stream IronRDP gets.

use std::sync::Arc;

use parking_lot::Mutex;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _, DuplexStream};
use tokio::task::JoinHandle;

use super::filter::LegacySecurity;
use super::frame::{frame_len, MAX_FRAME};
use super::{Error, Info, Options};

/// Capacity of the in-memory pipe towards IronRDP.
const PIPE: usize = 64 * 1024;

/// What the security layer shares with the code that runs the session.
struct Shared {
    filter: Mutex<LegacySecurity>,
    failure: Mutex<Option<Error>>,
}

/// Read-only view of a running security layer. Cheap to clone; holds no key material.
#[derive(Clone)]
pub struct LegacyHandle {
    shared: Arc<Shared>,
}

impl LegacyHandle {
    /// The negotiated method and level, and packet counters.
    pub fn info(&self) -> Info {
        self.shared.filter.lock().info()
    }

    /// Why the layer closed the connection, if it did. IronRDP only sees an end of stream; when
    /// its read fails, ask here for the real reason.
    pub fn failure(&self) -> Option<Error> {
        self.shared.failure.lock().clone()
    }
}

/// The result of [`wrap`].
pub struct Wrapped {
    /// Give this to `TokioFramed::new` instead of the socket.
    pub stream: DuplexStream,
    /// Status and failure reason.
    pub handle: LegacyHandle,
    /// Ends when either side closes. Aborting it closes the socket.
    pub pump: JoinHandle<Result<(), Error>>,
}

/// Starts the security layer on `socket` and returns the stream to hand to IronRDP.
///
/// IronRDP must be configured for Standard RDP Security only (`enable_tls` and `enable_credssp`
/// off, `enable_standard_rdp_security` on). Must be called inside a Tokio runtime.
pub fn wrap<S>(socket: S, options: Options) -> Wrapped
where
    S: AsyncRead + AsyncWrite + Send + 'static,
{
    let (stream, inner) = tokio::io::duplex(PIPE);
    let shared = Arc::new(Shared {
        filter: Mutex::new(LegacySecurity::new(options)),
        failure: Mutex::new(None),
    });
    let handle = LegacyHandle {
        shared: Arc::clone(&shared),
    };
    let pump = tokio::spawn(async move { pump(socket, inner, &shared).await });
    Wrapped {
        stream,
        handle,
        pump,
    }
}

/// Runs both directions. The reason for a failure is stored in `shared` BEFORE the pipe towards
/// IronRDP closes: IronRDP sees the end of the stream and then asks `LegacyHandle::failure`, so
/// the answer must already be there. The pipe halves therefore live in this function until the
/// reason is recorded.
async fn pump<S>(socket: S, inner: DuplexStream, shared: &Shared) -> Result<(), Error>
where
    S: AsyncRead + AsyncWrite + Send + 'static,
{
    let (mut server_read, mut server_write) = tokio::io::split(socket);
    let (mut client_read, mut client_write) = tokio::io::split(inner);
    let result = {
        let up = copy(&mut client_read, &mut server_write, |frame| {
            shared.filter.lock().client_frame(frame)
        });
        let down = copy(&mut server_read, &mut client_write, |frame| {
            shared.filter.lock().server_frame(frame)
        });
        // Both futures are polled concurrently, so a blocked write cannot stall the other way.
        tokio::select! {
            result = up => result,
            result = down => result,
        }
    };
    if let Err(error) = &result {
        tracing::warn!(%error, "legacy security layer closed the connection");
        *shared.failure.lock() = Some(error.clone());
    }
    // The halves are dropped here, after the reason is stored.
    drop((client_read, client_write, server_read, server_write));
    result
}

/// Moves whole frames from `from` to `to`, passing each through `transform`.
async fn copy<R, W>(
    mut from: R,
    mut to: W,
    mut transform: impl FnMut(Vec<u8>) -> Result<Vec<u8>, Error>,
) -> Result<(), Error>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut buffer: Vec<u8> = Vec::with_capacity(MAX_FRAME + 1024);
    loop {
        while let Some(len) = frame_len(&buffer)? {
            if buffer.len() < len {
                break;
            }
            let frame: Vec<u8> = buffer.drain(..len).collect();
            to.write_all(&transform(frame)?).await?;
        }
        to.flush().await?;
        if buffer.len() > 2 * MAX_FRAME {
            return Err(Error::Malformed("oversized frame"));
        }
        if from.read_buf(&mut buffer).await? == 0 {
            if !buffer.is_empty() {
                // The peer went away in the middle of a frame (a crashed server, a cut cable).
                // Say so, instead of showing IronRDP a clean end of stream.
                return Err(Error::Truncated);
            }
            to.shutdown().await?;
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::duplex;

    use super::*;

    /// Waits until the pump has finished and returns why.
    async fn failure_of(wrapped: Wrapped) -> Option<Error> {
        let _ = wrapped.pump.await;
        wrapped.handle.failure()
    }

    #[tokio::test]
    async fn a_server_that_closes_inside_a_frame_is_reported() {
        let (server, client) = duplex(1024);
        let wrapped = wrap(client, Options::default());
        let mut server = server;
        // TPKT header announcing 100 bytes, only 10 delivered, then the socket closes.
        server
            .write_all(&[3, 0, 0, 100, 1, 2, 3, 4, 5, 6])
            .await
            .expect("write");
        drop(server);
        assert_eq!(failure_of(wrapped).await, Some(Error::Truncated));
    }

    #[tokio::test]
    async fn the_reason_is_set_before_the_stream_ends() {
        let (mut server, client) = duplex(1024);
        let mut wrapped = wrap(client, Options::default());
        server.write_all(&[0x07, 0x10, 0, 0]).await.expect("write");
        // IronRDP's read ends; the reason must be there at once, without joining the pump.
        let mut rest = Vec::new();
        wrapped.stream.read_to_end(&mut rest).await.expect("eof");
        assert_eq!(
            wrapped.handle.failure(),
            Some(Error::Malformed("frame header"))
        );
    }

    #[tokio::test]
    async fn a_header_that_is_no_frame_closes_the_connection() {
        let (mut server, client) = duplex(1024);
        let wrapped = wrap(client, Options::default());
        server.write_all(&[0x07, 0x10, 0, 0]).await.expect("write");
        assert_eq!(
            failure_of(wrapped).await,
            Some(Error::Malformed("frame header"))
        );
    }

    #[tokio::test]
    async fn a_clean_close_is_not_a_failure() {
        let (server, client) = duplex(1024);
        let mut wrapped = wrap(client, Options::default());
        drop(server);
        let mut rest = Vec::new();
        wrapped.stream.read_to_end(&mut rest).await.expect("eof");
        assert!(rest.is_empty());
        assert_eq!(failure_of(wrapped).await, None);
    }

    #[tokio::test]
    async fn a_server_choosing_fips_is_refused_end_to_end() {
        let (mut server, client) = duplex(4096);
        let mut wrapped = wrap(client, Options::default());
        // X.224 Connection Request without cookie, MCS Connect Initial with a security block.
        let cr = [3, 0, 0, 19, 14, 0xe0, 0, 0, 0, 0, 0, 1, 0, 8, 0, 0, 0, 0, 0];
        wrapped.stream.write_all(&cr).await.expect("cr");
        let mut got = [0_u8; 19];
        server.read_exact(&mut got).await.expect("cr at server");
        assert_eq!(got, cr);
        server
            .write_all(&[3, 0, 0, 11, 6, 0xd0, 0, 0, 0, 0, 0])
            .await
            .expect("cc");
        let mut cc = [0_u8; 11];
        wrapped
            .stream
            .read_exact(&mut cc)
            .await
            .expect("cc at client");
        let mut ci = vec![3, 0, 0, 0, 2, 0xf0, 0x80];
        ci.extend(b"Duca\x20");
        ci.extend([0x02, 0xc0, 12, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        ci[3] = u8::try_from(ci.len()).expect("small");
        wrapped.stream.write_all(&ci).await.expect("ci");
        let mut at_server = vec![0_u8; ci.len()];
        server
            .read_exact(&mut at_server)
            .await
            .expect("ci at server");
        assert_eq!(
            at_server[at_server.len() - 8..][..4],
            0x0b_u32.to_le_bytes()
        );
        // Connect Response: FIPS at level 4.
        let mut security = Vec::new();
        for v in [0x10_u32, 4, 32, 0] {
            security.extend(v.to_le_bytes());
        }
        security.extend([0_u8; 32]);
        let mut response = vec![3, 0, 0, 0, 2, 0xf0, 0x80];
        response.extend(b"McDn\x20");
        response.extend([0x02, 0x0c]);
        response.extend(
            u16::try_from(security.len() + 4)
                .expect("small")
                .to_le_bytes(),
        );
        response.extend(security);
        response.extend([0x03, 0x0c, 8, 0, 0xeb, 3, 0, 0]);
        let len = u16::try_from(response.len()).expect("small");
        response[2..4].copy_from_slice(&len.to_be_bytes());
        server.write_all(&response).await.expect("response");
        // IronRDP's side sees the end of the stream, and the handle says why.
        let mut rest = Vec::new();
        wrapped.stream.read_to_end(&mut rest).await.expect("eof");
        assert!(
            rest.is_empty(),
            "nothing of the refused response is forwarded"
        );
        assert_eq!(
            failure_of(wrapped).await,
            Some(Error::Unsupported("FIPS encryption"))
        );
    }
}
