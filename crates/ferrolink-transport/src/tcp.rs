//! Owned by T-016: TCP connect with DNS resolution and timeouts.

use std::io::ErrorKind;
use std::net::SocketAddr;
use std::time::Duration;

use tokio::net::TcpStream;
use tokio::time::timeout;

use crate::api::TransportError;

/// Resolves `host` and connects to the first address that answers. `limit` applies to the name
/// lookup and to each address on its own.
pub(crate) async fn connect(
    host: &str,
    port: u16,
    limit: Duration,
) -> Result<TcpStream, TransportError> {
    let target = format!("{host} port {port}");
    let addrs: Vec<SocketAddr> = match timeout(limit, tokio::net::lookup_host((host, port))).await {
        Ok(Ok(addrs)) => addrs.collect(),
        Ok(Err(error)) => {
            tracing::debug!(%error, host, "name lookup failed");
            return Err(TransportError::Dns(host.to_owned()));
        }
        Err(_) => return Err(TransportError::Timeout(target)),
    };
    if addrs.is_empty() {
        return Err(TransportError::Dns(host.to_owned()));
    }
    connect_any(&addrs, target, limit).await
}

/// Tries each address in order.
async fn connect_any(
    addrs: &[SocketAddr],
    target: String,
    limit: Duration,
) -> Result<TcpStream, TransportError> {
    let mut errors = Vec::new();
    for addr in addrs {
        match timeout(limit, TcpStream::connect(addr)).await {
            Ok(Ok(stream)) => {
                stream.set_nodelay(true)?;
                return Ok(stream);
            }
            Ok(Err(error)) => {
                tracing::debug!(%error, %addr, "connect failed");
                errors.push(error);
            }
            Err(_) => {
                tracing::debug!(%addr, "connect timed out");
                errors.push(ErrorKind::TimedOut.into());
            }
        }
    }
    Err(failure(errors, target))
}

/// The error for a set of failed attempts: `Refused` if any was refused, else the last error that
/// is not a timeout, else `Timeout`.
fn failure(errors: Vec<std::io::Error>, target: String) -> TransportError {
    if errors
        .iter()
        .any(|e| e.kind() == ErrorKind::ConnectionRefused)
    {
        return TransportError::Refused(target);
    }
    match errors
        .into_iter()
        .rev()
        .find(|e| e.kind() != ErrorKind::TimedOut)
    {
        Some(error) => TransportError::Io(error),
        None => TransportError::Timeout(target),
    }
}

#[cfg(test)]
mod tests {
    use tokio::net::TcpListener;

    use super::*;

    const LIMIT: Duration = Duration::from_secs(10);

    #[tokio::test]
    async fn connect_tcp_success() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let stream = crate::api::connect_tcp("127.0.0.1", port, LIMIT)
            .await
            .unwrap();
        assert!(stream.nodelay().unwrap());
    }

    #[tokio::test]
    async fn connect_tcp_refused_maps_error() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let result = crate::api::connect_tcp("127.0.0.1", port, LIMIT).await;
        assert!(
            matches!(result, Err(TransportError::Refused(_))),
            "{result:?}"
        );
    }

    #[tokio::test]
    async fn connect_tcp_dns_failure() {
        let result = crate::api::connect_tcp("nonexistent.invalid", 3389, LIMIT).await;
        assert!(matches!(result, Err(TransportError::Dns(_))), "{result:?}");
    }

    #[test]
    fn connect_failures_map_by_kind() {
        let map = |kinds: &[ErrorKind]| {
            let errors = kinds.iter().map(|&kind| kind.into()).collect();
            failure(errors, "test".to_owned())
        };
        let timed_out = map(&[ErrorKind::TimedOut, ErrorKind::TimedOut]);
        assert!(matches!(timed_out, TransportError::Timeout(_)));
        let refused = map(&[ErrorKind::ConnectionRefused, ErrorKind::TimedOut]);
        assert!(matches!(refused, TransportError::Refused(_)));
        let other = map(&[ErrorKind::PermissionDenied, ErrorKind::TimedOut]);
        assert!(matches!(other, TransportError::Io(_)));
    }

    #[tokio::test]
    async fn connect_tcp_tries_next_address() {
        let closed = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let closed_addr = closed.local_addr().unwrap();
        drop(closed);
        let open = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let open_addr = open.local_addr().unwrap();
        let stream = connect_any(&[closed_addr, open_addr], "test".to_owned(), LIMIT)
            .await
            .unwrap();
        assert_eq!(stream.peer_addr().unwrap(), open_addr);
    }
}
