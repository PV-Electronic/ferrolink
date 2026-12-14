//! Runs [`LegacySecurity`] between a socket and the stream IronRDP gets.

use std::sync::{Arc, Mutex, PoisonError};

use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _, DuplexStream};
use tokio::task::JoinHandle;

use crate::filter::LegacySecurity;
use crate::Error;

const BUFFER: usize = 64 * 1024;

pub struct Wrapped {
    /// Give this to `TokioFramed::new` instead of the socket.
    pub stream: DuplexStream,
    pub state: Arc<Mutex<LegacySecurity>>,
    /// Ends when either side closes. An error here is the reason IronRDP saw an EOF.
    pub pump: JoinHandle<Result<(), Error>>,
}

pub fn wrap<S>(socket: S, methods: u32) -> Wrapped
where
    S: AsyncRead + AsyncWrite + Send + 'static,
{
    let (stream, inner) = tokio::io::duplex(BUFFER);
    let state = Arc::new(Mutex::new(LegacySecurity::new(methods)));
    let shared = Arc::clone(&state);
    let pump = tokio::spawn(async move {
        let (server_read, server_write) = tokio::io::split(socket);
        let (client_read, client_write) = tokio::io::split(inner);
        let up = copy(client_read, server_write, |frame| {
            let mut state = shared.lock().unwrap_or_else(PoisonError::into_inner);
            state.client_frame(frame)
        });
        let down = copy(server_read, client_write, |frame| {
            let mut state = shared.lock().unwrap_or_else(PoisonError::into_inner);
            state.server_frame(frame)
        });
        // Both futures are polled concurrently, so a blocked write cannot stall the other way.
        tokio::select! {
            result = up => result,
            result = down => result,
        }
    });
    Wrapped {
        stream,
        state,
        pump,
    }
}

async fn copy<R, W>(
    mut from: R,
    mut to: W,
    mut transform: impl FnMut(Vec<u8>) -> Result<Vec<u8>, Error>,
) -> Result<(), Error>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut buffer = Vec::with_capacity(BUFFER);
    loop {
        while let Some(len) = frame_len(&buffer)? {
            if buffer.len() < len {
                break;
            }
            let frame: Vec<u8> = buffer.drain(..len).collect();
            to.write_all(&transform(frame)?).await?;
        }
        to.flush().await?;
        if from.read_buf(&mut buffer).await? == 0 {
            to.shutdown().await?;
            return Ok(());
        }
    }
}

/// Length of the TPKT or fast-path frame that starts the buffer, if the header is complete.
fn frame_len(data: &[u8]) -> Result<Option<usize>, Error> {
    let len = match *data {
        [3, _, a, b, ..] => usize::from(u16::from_be_bytes([a, b])),
        [3, ..] | [] | [_] => return Ok(None),
        [_, a, ..] if a & 0x80 == 0 => usize::from(a),
        [_, a, b, ..] => usize::from(u16::from_be_bytes([a & 0x7f, b])),
        _ => return Ok(None),
    };
    if len < 2 {
        return Err(Error::Malformed("frame length"));
    }
    Ok(Some(len))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_lengths() {
        assert_eq!(frame_len(&[3, 0, 1, 2]), Ok(Some(258)));
        assert_eq!(frame_len(&[3, 0, 1]), Ok(None));
        assert_eq!(frame_len(&[0, 5]), Ok(Some(5)));
        assert_eq!(frame_len(&[0, 0x81, 0x02]), Ok(Some(258)));
        assert!(frame_len(&[0, 0]).is_err());
    }
}
