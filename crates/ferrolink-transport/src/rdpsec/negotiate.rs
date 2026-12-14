//! Finding out whether a server offers only Standard RDP Security (MS-RDPBCGR 2.2.1.1,
//! 2.2.1.2). The probe sends an X.224 Connection Request that offers TLS and CredSSP and no
//! cookie, reads the Connection Confirm and closes. It sends no user name and no credentials.
//!
//! IronRDP does not report this case in one way: Windows answers with a negotiation failure
//! (`SSL_NOT_ALLOWED_BY_SERVER`), xrdp with a response that selects Standard RDP Security.
//! Both, and a server that answers without negotiation data, are [`ServerChoice::StandardOnly`].

use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};

use super::frame::frame_len;
use super::Error;

const TYPE_RESPONSE: u8 = 2;
const TYPE_FAILURE: u8 = 3;
/// `SSL_NOT_ALLOWED_BY_SERVER`: configured for Standard RDP Security only.
const SSL_NOT_ALLOWED_BY_SERVER: u32 = 2;
/// PROTOCOL_SSL | PROTOCOL_HYBRID | PROTOCOL_HYBRID_EX.
const OFFERED: u32 = 0x0b;

/// What the server answered to a request for TLS and CredSSP.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerChoice {
    /// The server selected an external security protocol (TLS, CredSSP): connect normally.
    External(u32),
    /// The server offers only Standard RDP Security.
    StandardOnly,
    /// The server refused for another reason; the failure code of RDP_NEG_FAILURE.
    Refused(u32),
}

/// The Connection Request the probe sends: no cookie, TLS and CredSSP offered.
pub fn probe_request() -> [u8; 19] {
    let mut frame = [3, 0, 0, 19, 14, 0xe0, 0, 0, 0, 0, 0, 1, 0, 8, 0, 0, 0, 0, 0];
    frame[15..19].copy_from_slice(&OFFERED.to_le_bytes());
    frame
}

/// Classifies one X.224 Connection Confirm frame (TPKT header included).
///
/// # Errors
/// [`Error::Malformed`] if the frame is not a well-formed Connection Confirm.
pub fn classify_confirm(frame: &[u8]) -> Result<ServerChoice, Error> {
    let bad = Error::Malformed("connection confirm");
    if frame_len(frame)? != Some(frame.len()) || frame.first() != Some(&3) {
        return Err(bad);
    }
    // TPKT (4), length indicator, CC TPDU code, dst ref, src ref, class: 11 bytes.
    if frame.get(5) != Some(&0xd0) {
        return Err(bad);
    }
    let Some(data) = frame.get(11..) else {
        return Err(bad);
    };
    if data.is_empty() {
        return Ok(ServerChoice::StandardOnly);
    }
    let &[kind, _flags, 8, 0, a, b, c, d] = data.get(..8).ok_or_else(|| bad.clone())? else {
        return Err(bad);
    };
    let value = u32::from_le_bytes([a, b, c, d]);
    match kind {
        TYPE_RESPONSE if value == 0 => Ok(ServerChoice::StandardOnly),
        TYPE_RESPONSE => Ok(ServerChoice::External(value)),
        TYPE_FAILURE if value == SSL_NOT_ALLOWED_BY_SERVER => Ok(ServerChoice::StandardOnly),
        TYPE_FAILURE => Ok(ServerChoice::Refused(value)),
        _ => Err(bad),
    }
}

/// Asks the server what it supports. Use a socket that is thrown away afterwards: the server
/// treats the exchange as a connection attempt that ends after the Connection Confirm.
///
/// # Errors
/// [`Error::Io`] on socket errors, [`Error::Malformed`] for an answer that is not a Connection
/// Confirm, [`Error::Truncated`] if the server closes inside the frame.
pub async fn probe<S>(socket: &mut S) -> Result<ServerChoice, Error>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    socket.write_all(&probe_request()).await?;
    socket.flush().await?;
    let mut buffer = Vec::with_capacity(64);
    loop {
        if let Some(len) = frame_len(&buffer)? {
            // A Connection Confirm is tiny; refuse anything that is not.
            if len > 64 {
                return Err(Error::Malformed("connection confirm"));
            }
            if buffer.len() >= len {
                buffer.truncate(len);
                return classify_confirm(&buffer);
            }
        }
        if socket.read_buf(&mut buffer).await? == 0 {
            return Err(Error::Truncated);
        }
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::duplex;

    use super::*;

    fn confirm(neg: &[u8]) -> Vec<u8> {
        let mut frame = vec![3, 0, 0, 0, 0, 0xd0, 0, 0, 0x12, 0x34, 0];
        frame[4] = u8::try_from(neg.len() + 6).expect("small");
        frame.extend(neg);
        let len = u16::try_from(frame.len()).expect("small");
        frame[2..4].copy_from_slice(&len.to_be_bytes());
        frame
    }

    #[test]
    fn classifies_the_answers() {
        let rsp = |p: u8| confirm(&[2, 0, 8, 0, p, 0, 0, 0]);
        let fail = |c: u8| confirm(&[3, 0, 8, 0, c, 0, 0, 0]);
        assert_eq!(classify_confirm(&rsp(1)), Ok(ServerChoice::External(1)));
        assert_eq!(classify_confirm(&rsp(2)), Ok(ServerChoice::External(2)));
        assert_eq!(classify_confirm(&rsp(0)), Ok(ServerChoice::StandardOnly));
        assert_eq!(
            classify_confirm(&confirm(&[])),
            Ok(ServerChoice::StandardOnly)
        );
        assert_eq!(classify_confirm(&fail(2)), Ok(ServerChoice::StandardOnly));
        assert_eq!(classify_confirm(&fail(5)), Ok(ServerChoice::Refused(5)));
    }

    #[test]
    fn malformed_confirms_are_errors() {
        let good = confirm(&[2, 0, 8, 0, 1, 0, 0, 0]);
        for len in 0..good.len() {
            assert!(classify_confirm(&good[..len]).is_err(), "length {len}");
        }
        let mut not_cc = good.clone();
        not_cc[5] = 0xe0;
        assert!(classify_confirm(&not_cc).is_err());
        assert!(classify_confirm(&confirm(&[9, 0, 8, 0, 0, 0, 0, 0])).is_err());
        assert!(classify_confirm(&confirm(&[2, 0, 9, 0, 0, 0, 0, 0])).is_err());
        assert!(classify_confirm(&confirm(&[2, 0, 8])).is_err());
        assert!(classify_confirm(&[0x04, 5, 0, 0, 0]).is_err());
    }

    #[test]
    fn the_request_is_a_well_formed_cr_without_cookie() {
        let request = probe_request();
        assert_eq!(frame_len(&request), Ok(Some(19)));
        assert_eq!(usize::from(request[4]), request.len() - 5);
        assert_eq!(request[5], 0xe0);
        assert_eq!(request[11..15], [1, 0, 8, 0]);
        assert_eq!(request[15..], 0x0b_u32.to_le_bytes());
    }

    #[tokio::test]
    async fn probe_reads_one_confirm_even_when_it_arrives_in_pieces() {
        let (mut server, mut client) = duplex(256);
        let answer = confirm(&[3, 0, 8, 0, 2, 0, 0, 0]);
        let task = tokio::spawn(async move {
            let mut request = [0_u8; 19];
            server.read_exact(&mut request).await.expect("request");
            assert_eq!(request, probe_request());
            for piece in answer.chunks(3) {
                server.write_all(piece).await.expect("piece");
                tokio::task::yield_now().await;
            }
            server
        });
        assert_eq!(probe(&mut client).await, Ok(ServerChoice::StandardOnly));
        let _ = task.await;
    }

    #[tokio::test]
    async fn probe_rejects_junk_and_early_close() {
        let (mut server, mut client) = duplex(256);
        server.write_all(&[3, 0, 0, 200]).await.expect("junk");
        assert!(probe(&mut client).await.is_err());
        let (server, mut client) = duplex(256);
        drop(server);
        assert!(probe(&mut client).await.is_err());
    }
}
