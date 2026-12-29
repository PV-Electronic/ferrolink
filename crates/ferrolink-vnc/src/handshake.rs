//! RFB handshake: version, security type, client and server init.

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::auth;
use crate::config::VncConfig;
use crate::error::{protocol, VncError};
use crate::rects::MAX_DIM;

const SEC_NONE: u8 = 1;
const SEC_VNC: u8 = 2;
const SEC_APPLE: u8 = 30;
const MAX_TEXT: usize = 64 * 1024;
const DH_KEY_MIN: usize = 64;
const DH_KEY_MAX: usize = 1024;

/// The server's first screen description.
pub(crate) struct ServerInit {
    /// Desktop width in pixels.
    pub(crate) width: u16,
    /// Desktop height in pixels.
    pub(crate) height: u16,
}

/// A login method this client implements.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Method {
    /// Apple Diffie-Hellman login (type 30).
    Apple,
    /// VNC password challenge (type 2).
    Vnc,
    /// No login (type 1).
    None,
}

impl Method {
    /// Label shown in the security info.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Apple => "Apple account",
            Self::Vnc => "VNC password",
            Self::None => "none",
        }
    }

    fn code(self) -> u8 {
        match self {
            Self::Apple => SEC_APPLE,
            Self::Vnc => SEC_VNC,
            Self::None => SEC_NONE,
        }
    }
}

/// Picks the login method: Apple (with a user name), then VNC (with a password), then none (only
/// without a password).
pub(crate) fn choose(
    offered: &[u8],
    has_user: bool,
    has_password: bool,
) -> Result<Method, VncError> {
    if has_user && offered.contains(&SEC_APPLE) {
        Ok(Method::Apple)
    } else if has_password && offered.contains(&SEC_VNC) {
        Ok(Method::Vnc)
    } else if !has_password && offered.contains(&SEC_NONE) {
        Ok(Method::None)
    } else if offered.contains(&SEC_APPLE) && !has_user {
        Err(VncError::Auth(
            "this server needs an Apple account name".to_owned(),
        ))
    } else if offered.contains(&SEC_VNC) && !has_password {
        Err(VncError::Auth(
            "this server needs a VNC password".to_owned(),
        ))
    } else {
        Err(VncError::Auth(
            "the server offers no login method this client supports".to_owned(),
        ))
    }
}

/// Parameters the server sent in the Apple exchange, kept for the failure message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AppleParams {
    /// Diffie-Hellman generator.
    generator: u16,
    /// Length of the prime and of the keys, in bytes.
    key_len: usize,
}

/// Runs the whole handshake and returns the login label and the server's size.
pub(crate) async fn run<S>(
    io: &mut S,
    cfg: &VncConfig,
) -> Result<(&'static str, ServerInit), VncError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    version(io).await?;
    let method = security(io, cfg).await?;
    io.write_all(&[u8::from(cfg.shared)]).await?;
    let init = server_init(io).await?;
    Ok((method.label(), init))
}

async fn version<S>(io: &mut S) -> Result<(), VncError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut banner = [0u8; 12];
    io.read_exact(&mut banner).await?;
    let text =
        std::str::from_utf8(&banner).map_err(|_| protocol("server did not send an RFB version"))?;
    let minor: u32 = text
        .strip_prefix("RFB 003.")
        .and_then(|rest| rest.get(..3))
        .and_then(|digits| digits.parse().ok())
        .ok_or_else(|| protocol("server did not send an RFB version"))?;
    if minor < 7 {
        return Err(protocol(format!(
            "server speaks RFB 3.{minor}, version 3.7 or newer is needed"
        )));
    }
    io.write_all(b"RFB 003.008\n").await?;
    io.flush().await?;
    Ok(())
}

async fn security<S>(io: &mut S, cfg: &VncConfig) -> Result<Method, VncError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let count = io.read_u8().await?;
    if count == 0 {
        let reason = read_text(io).await?;
        return Err(VncError::Refused(reason));
    }
    let mut offered = vec![0u8; usize::from(count)];
    io.read_exact(&mut offered).await?;
    let has_password = !cfg.password_is_empty();
    let method = choose(&offered, !cfg.username.is_empty(), has_password)?;
    tracing::debug!(security = method.label(), "vnc security type chosen");
    io.write_all(&[method.code()]).await?;
    let apple = match method {
        Method::Apple => Some(apple_login(io, cfg).await?),
        Method::Vnc => {
            vnc_login(io, cfg).await?;
            None
        }
        Method::None => None,
    };
    let result = io.read_u32().await?;
    if result != 0 {
        let reason = read_text(io).await?;
        let reason = if reason.is_empty() {
            "login failed".to_owned()
        } else {
            reason
        };
        let reason = match apple {
            Some(params) => format!("{reason}{}", apple_facts(params, &offered)),
            None => reason,
        };
        return Err(VncError::Auth(reason));
    }
    Ok(method)
}

/// Protocol facts of a refused Apple login, appended to the failure message. None is a secret.
fn apple_facts(params: AppleParams, offered: &[u8]) -> String {
    let list = offered
        .iter()
        .map(u8::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        " (method {SEC_APPLE}, key {} bytes, generator {}, server offered [{list}])",
        params.key_len, params.generator
    )
}

async fn apple_login<S>(io: &mut S, cfg: &VncConfig) -> Result<AppleParams, VncError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let generator = io.read_u16().await?;
    let key_len = usize::from(io.read_u16().await?);
    if !(DH_KEY_MIN..=DH_KEY_MAX).contains(&key_len) {
        return Err(protocol("server Diffie-Hellman key length is out of range"));
    }
    let mut prime = vec![0u8; key_len];
    io.read_exact(&mut prime).await?;
    let mut server_public = vec![0u8; key_len];
    io.read_exact(&mut server_public).await?;
    let mut private = vec![0u8; key_len];
    getrandom::fill(&mut private)
        .map_err(|error| VncError::Auth(format!("cannot create a random key: {error}")))?;
    let mut random = [0u8; 128];
    getrandom::fill(&mut random)
        .map_err(|error| VncError::Auth(format!("cannot create a random key: {error}")))?;
    let answer = auth::apple_answer(
        &private,
        &random,
        generator,
        &prime,
        &server_public,
        &cfg.username,
        cfg.password_text(),
    );
    zeroize::Zeroize::zeroize(&mut private);
    zeroize::Zeroize::zeroize(&mut random);
    let answer = answer?;
    io.write_all(&answer.encrypted).await?;
    io.write_all(&answer.public).await?;
    io.flush().await?;
    Ok(AppleParams { generator, key_len })
}

async fn vnc_login<S>(io: &mut S, cfg: &VncConfig) -> Result<(), VncError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut challenge = [0u8; 16];
    io.read_exact(&mut challenge).await?;
    let response = auth::des_response(cfg.password_text().as_bytes(), &challenge);
    io.write_all(&response).await?;
    io.flush().await?;
    Ok(())
}

async fn server_init<S>(io: &mut S) -> Result<ServerInit, VncError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let width = io.read_u16().await?;
    let height = io.read_u16().await?;
    let mut pixel_format = [0u8; 16];
    io.read_exact(&mut pixel_format).await?;
    let _name = read_text(io).await?;
    if width == 0 || height == 0 || width > MAX_DIM || height > MAX_DIM {
        return Err(protocol("server desktop size is out of range"));
    }
    Ok(ServerInit { width, height })
}

/// A text with a u32 length prefix, bounded to 64 KiB before it is allocated.
async fn read_text<S>(io: &mut S) -> Result<String, VncError>
where
    S: AsyncRead + Unpin,
{
    let len = usize::try_from(io.read_u32().await?).unwrap_or(usize::MAX);
    if len > MAX_TEXT {
        return Err(protocol("server text is too long"));
    }
    let mut buf = vec![0u8; len];
    io.read_exact(&mut buf).await?;
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apple_facts_list_the_offered_methods() {
        let params = AppleParams {
            generator: 2,
            key_len: 66,
        };
        assert_eq!(
            apple_facts(params, &[1, 2, 30]),
            " (method 30, key 66 bytes, generator 2, server offered [1, 2, 30])"
        );
        assert_eq!(
            apple_facts(params, &[]),
            " (method 30, key 66 bytes, generator 2, server offered [])"
        );
    }

    #[test]
    fn method_order() {
        assert!(matches!(choose(&[1, 2, 30], true, true), Ok(Method::Apple)));
        assert!(matches!(choose(&[1, 2], false, true), Ok(Method::Vnc)));
        assert!(matches!(choose(&[1, 2], false, false), Ok(Method::None)));
        assert!(matches!(choose(&[2], false, false), Err(VncError::Auth(_))));
        assert!(matches!(
            choose(&[30], false, false),
            Err(VncError::Auth(_))
        ));
    }
}
