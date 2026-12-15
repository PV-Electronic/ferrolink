//! The sans-IO security layer: whole frames in, whole frames out.
//!
//! IronRDP only speaks to a server that has `ENCRYPTION_LEVEL_NONE`. This layer sits between the
//! socket and IronRDP and makes both sides believe that: it advertises the encryption methods
//! in the Client Connect Initial, reads the server's security data out of the Connect Response
//! and blanks it for IronRDP, performs the Security Exchange before the first data PDU, and
//! from then on adds (client to server) or removes (server to client) the security header,
//! MAC and RC4 encryption of every PDU (MS-RDPBCGR 5.3, 2.2.8.1.1.2, 2.2.9.1.1.3).
//!
//! Hostile input: every length is checked before use, a frame that cannot be explained makes
//! the whole connection fail with an [`Error`], and no state is kept between frames beyond
//! fixed-size counters, a 32-byte random and the parsed public key.

use std::borrow::Cow;

use ironrdp_core::{decode, encode_vec};
use ironrdp_pdu::mcs::{McsMessage, SendDataIndication, SendDataRequest};
use ironrdp_pdu::x224::X224;
use zeroize::Zeroize;

use super::cert::{self, PublicKey};
use super::frame::{
    gcc_block, join_fast_path, split_fast_path, u16_at, u32_at, FP_ENCRYPTED, FP_SECURE_CHECKSUM,
};
use super::keys::{SessionKeys, Strength};
use super::{Error, Info, Options};

const SEC_EXCHANGE_PKT: u16 = 0x0001;
const SEC_TRANSPORT_REQ: u16 = 0x0002;
const SEC_ENCRYPT: u16 = 0x0008;
const SEC_INFO_PKT: u16 = 0x0040;
const SEC_LICENSE_PKT: u16 = 0x0080;
/// From the server: SEC_LICENSE_ENCRYPT_CS. From the client: SEC_LICENSE_ENCRYPT_SC.
const SEC_LICENSE_ENCRYPT: u16 = 0x0200;
const SEC_REDIRECTION_PKT: u16 = 0x0400;
const SEC_SECURE_CHECKSUM: u16 = 0x0800;
const SEC_AUTODETECT_REQ: u16 = 0x1000;
const SEC_HEARTBEAT: u16 = 0x4000;
const SEC_FLAGSHI_VALID: u16 = 0x8000;
/// PDUs that keep a basic security header for IronRDP even without encryption.
const SPECIAL: u16 =
    SEC_LICENSE_PKT | SEC_TRANSPORT_REQ | SEC_AUTODETECT_REQ | SEC_HEARTBEAT | SEC_REDIRECTION_PKT;

const LEVEL_NONE: u32 = 0;
const LEVEL_LOW: u32 = 1;
const LEVEL_HIGH: u32 = 3;
const LEVEL_FIPS: u32 = 4;
const METHOD_FIPS: u32 = 0x10;

/// Largest `serverCertificate` accepted; the whole GCC block cannot exceed 64 KiB anyway.
const MAX_CERT: usize = 0x8000;
/// The client and server random of 5.3.4.
const RANDOM_LEN: usize = 32;
/// Bytes of the basic security header.
const BASIC_HEADER: usize = 4;
/// Basic security header plus the 8-byte MAC.
const SIGNED_HEADER: usize = 12;

/// The security layer for one connection. Holds key material: no `Debug`, zeroed on drop.
pub(crate) struct LegacySecurity {
    options: Options,
    client_frames: u32,
    server_frames: u32,
    info: Info,
    server_random: [u8; RANDOM_LEN],
    server_key: Option<PublicKey>,
    keys: Option<SessionKeys>,
    io_channel: u16,
    message_channel: Option<u16>,
    /// The server asked for licensing PDUs to be encrypted in both directions.
    encrypt_license: bool,
    /// The first PDU that is not a licensing PDU has arrived.
    licensing_over: bool,
}

impl Drop for LegacySecurity {
    fn drop(&mut self) {
        self.server_random.zeroize();
    }
}

impl LegacySecurity {
    /// Starts a connection with the given policy.
    pub(crate) fn new(options: Options) -> Self {
        Self {
            options,
            client_frames: 0,
            server_frames: 0,
            info: Info::default(),
            server_random: [0; RANDOM_LEN],
            server_key: None,
            keys: None,
            io_channel: 0,
            message_channel: None,
            encrypt_license: false,
            licensing_over: false,
        }
    }

    /// What was negotiated and how many packets went each way. Contains no key material.
    pub(crate) fn info(&self) -> Info {
        let mut info = self.info;
        if let Some(keys) = &self.keys {
            info.sent = keys.encrypt.total();
            info.received = keys.decrypt.total();
        }
        info
    }

    /// Whether the server answered with a security level that encrypts anything.
    fn encrypting(&self) -> bool {
        self.info.level != LEVEL_NONE
    }

    /// One frame from IronRDP. Returns the bytes for the server (one or two frames).
    pub(crate) fn client_frame(&mut self, frame: Vec<u8>) -> Result<Vec<u8>, Error> {
        let index = self.client_frames;
        self.client_frames = index.saturating_add(1);
        match index {
            0 => Ok(self.connection_request(frame)),
            1 => self.connect_initial(frame),
            _ if self.server_frames < 2 => Err(Error::Malformed("data before the server response")),
            _ if !self.encrypting() => Ok(frame),
            _ if frame.first() == Some(&3) => self.client_slow_path(frame),
            _ => self.client_fast_path(frame),
        }
    }

    /// One frame from the server. Returns the frame for IronRDP.
    pub(crate) fn server_frame(&mut self, frame: Vec<u8>) -> Result<Vec<u8>, Error> {
        let index = self.server_frames;
        self.server_frames = index.saturating_add(1);
        match index {
            0 => Ok(frame),
            1 => self.connect_response(frame),
            _ if !self.encrypting() => Ok(frame),
            _ if frame.first() == Some(&3) => self.server_slow_path(frame),
            _ => self.server_fast_path(frame),
        }
    }

    /// X.224 Connection Request: optionally removes the routing cookie, which would send the
    /// user name over the network in the clear before any encryption exists.
    fn connection_request(&self, frame: Vec<u8>) -> Vec<u8> {
        if self.options.strip_cookie {
            strip_cookie(&frame).unwrap_or(frame)
        } else {
            frame
        }
    }

    /// MCS Connect Initial: advertise the encryption methods in the client security data.
    fn connect_initial(&self, mut frame: Vec<u8>) -> Result<Vec<u8>, Error> {
        let at = gcc_block(&frame, b"Duca", 0xC002)?;
        let methods = self.options.methods.to_le_bytes();
        let end = at
            .checked_add(4)
            .ok_or(Error::Malformed("client security data"))?;
        frame
            .get_mut(at..end)
            .ok_or(Error::Malformed("client security data"))?
            .copy_from_slice(&methods);
        Ok(frame)
    }

    /// Reads SC_SECURITY, then zeroes method and level in place so IronRDP sees no encryption.
    /// IronRDP skips the rest of the block when both are zero, so no length changes.
    fn connect_response(&mut self, mut frame: Vec<u8>) -> Result<Vec<u8>, Error> {
        let security = gcc_block(&frame, b"McDn", 0x0C02)?;
        let method = u32_at(&frame, security)?;
        let level = u32_at(&frame, security + 4)?;
        let network = gcc_block(&frame, b"McDn", 0x0C03)?;
        self.io_channel = u16_at(&frame, network)?;
        self.message_channel = match gcc_block(&frame, b"McDn", 0x0C04) {
            Ok(message) => Some(u16_at(&frame, message)?),
            Err(_) => None,
        };
        self.info.method = method;
        self.info.level = level;
        tracing::debug!(method, level, "server security settings");
        if method == 0 && level == LEVEL_NONE {
            if !self.options.allow_no_encryption {
                return Err(Error::NoEncryption);
            }
            return Ok(frame);
        }
        self.check_policy(method, level)?;
        let random_len = u32_at(&frame, security + 8)?;
        let cert_len = usize::try_from(u32_at(&frame, security + 12)?)
            .map_err(|_| Error::Malformed("server security data"))?;
        if usize::try_from(random_len) != Ok(RANDOM_LEN) || cert_len > MAX_CERT {
            return Err(Error::Malformed("server security data"));
        }
        let random_at = security + 16;
        let cert_at = random_at + RANDOM_LEN;
        self.server_random.copy_from_slice(
            frame
                .get(random_at..cert_at)
                .ok_or(Error::Malformed("server random"))?,
        );
        let cert = frame
            .get(cert_at..cert_at + cert_len)
            .ok_or(Error::Malformed("server certificate"))?;
        self.info.x509 = cert.first() == Some(&2);
        // Parsing now means a certificate we cannot use ends the connection before anything
        // is sent.
        self.server_key = Some(cert::public_key(cert)?);
        frame
            .get_mut(security..security + 8)
            .ok_or(Error::Malformed("server security data"))?
            .fill(0);
        Ok(frame)
    }

    /// Refuses everything but a consistent, implemented, offered method and level.
    fn check_policy(&self, method: u32, level: u32) -> Result<(), Error> {
        if level == LEVEL_FIPS || method == METHOD_FIPS {
            return Err(Error::Unsupported("FIPS encryption"));
        }
        if method == 0 || !(LEVEL_LOW..=LEVEL_HIGH).contains(&level) {
            return Err(Error::Unsupported(
                "inconsistent encryption method and level",
            ));
        }
        if Strength::from_method(method).is_none() || method & self.options.methods == 0 {
            return Err(Error::Unsupported(
                "encryption method the client did not offer",
            ));
        }
        Ok(())
    }

    fn client_slow_path(&mut self, frame: Vec<u8>) -> Result<Vec<u8>, Error> {
        let request = match decode::<X224<McsMessage<'_>>>(&frame) {
            Ok(X224(McsMessage::SendDataRequest(request))) => request,
            // MCS domain PDUs (erect domain, attach user, channel join, disconnect) carry no
            // security header and no user data.
            Ok(_) => return Ok(frame),
            // Never forward a frame we cannot classify: it could be user data in the clear.
            Err(_) => return Err(Error::Malformed("client MCS PDU")),
        };
        let data = request.user_data.as_ref();
        let mut out = Vec::new();
        if self.keys.is_none() {
            // The first data PDU is the Client Info PDU: security commencement comes first.
            out = self.security_exchange(request.initiator_id, request.channel_id)?;
        }
        // IronRDP puts a basic security header on info and licensing PDUs (I/O channel) and on
        // everything on the message channel. Share Control PDUs (their pduType is never 0, so
        // bytes 2..4 are not 0) and virtual channel data have none.
        let has_header = Some(request.channel_id) == self.message_channel
            || (request.channel_id == self.io_channel
                && zero_pair(data)
                && u16_at(data, 0)? & (SEC_INFO_PKT | SEC_LICENSE_PKT) != 0);
        let (flags, body) = match data.get(BASIC_HEADER..) {
            Some(body) if has_header => (u16_at(data, 0)?, body),
            _ => (0, data),
        };
        if flags & SEC_LICENSE_PKT != 0 && !self.encrypt_license {
            out.extend(frame);
            return Ok(out);
        }
        let keys = self
            .keys
            .as_mut()
            .ok_or(Error::Malformed("no session keys"))?;
        let mut sealed = Vec::with_capacity(body.len().saturating_add(SIGNED_HEADER));
        sealed.extend((flags | SEC_ENCRYPT).to_le_bytes());
        sealed.extend([0, 0]);
        sealed.extend(keys.mac(body, None));
        sealed.extend_from_slice(body);
        if let Some(cipher) = sealed.get_mut(SIGNED_HEADER..) {
            keys.encrypt.apply(cipher);
        }
        out.extend(encode_request(
            request.initiator_id,
            request.channel_id,
            sealed,
        )?);
        Ok(out)
    }

    /// The Security Exchange PDU (2.2.1.10); creates the session keys.
    fn security_exchange(&mut self, initiator: u16, channel: u16) -> Result<Vec<u8>, Error> {
        let strength = Strength::from_method(self.info.method)
            .ok_or(Error::Unsupported("encryption method"))?;
        let public_key = self
            .server_key
            .take()
            .ok_or(Error::Malformed("no server key"))?;
        let mut client_random = [0_u8; RANDOM_LEN];
        fill_random(&mut client_random)?;
        let encrypted = public_key.encrypt(&client_random);
        self.keys = Some(SessionKeys::new(
            strength,
            &client_random,
            &self.server_random,
        ));
        client_random.zeroize();
        let encrypted = encrypted?;
        let mut data = Vec::with_capacity(8 + encrypted.len());
        data.extend((SEC_EXCHANGE_PKT | SEC_LICENSE_ENCRYPT).to_le_bytes());
        data.extend([0, 0]);
        data.extend(
            u32::try_from(encrypted.len())
                .map_err(|_| Error::Malformed("encrypted random"))?
                .to_le_bytes(),
        );
        data.extend(encrypted);
        encode_request(initiator, channel, data)
    }

    fn server_slow_path(&mut self, frame: Vec<u8>) -> Result<Vec<u8>, Error> {
        let indication = match decode::<X224<McsMessage<'_>>>(&frame) {
            Ok(X224(McsMessage::SendDataIndication(indication))) => indication,
            Ok(_) => return Ok(frame),
            Err(_) => return Err(Error::Malformed("server MCS PDU")),
        };
        let data = indication.user_data.as_ref();
        let flags = u16_at(data, 0)?;
        // At level low the server sends Share Control PDUs without any security header; their
        // first two bytes are a length, which may have the SEC_ENCRYPT bit set by chance. A
        // basic header has zero flags-high bytes, a Share Control PDU never does (pduType).
        let encrypted =
            flags & SEC_ENCRYPT != 0 && (self.info.level != LEVEL_LOW || zero_pair(data));
        let payload: Cow<'_, [u8]> = if encrypted {
            self.decrypted_pdu(data, flags)?
        } else if self.info.level == LEVEL_LOW {
            // At ENCRYPTION_LEVEL_LOW the server does not encrypt; its PDUs may carry a plain
            // basic header (flags 0) that IronRDP does not expect. A Share Control PDU cannot
            // have 0 in bytes 2..4.
            if flags & !SEC_FLAGSHI_VALID == 0 && zero_pair(data) {
                Cow::Borrowed(
                    data.get(BASIC_HEADER..)
                        .ok_or(Error::Malformed("security header"))?,
                )
            } else {
                return Ok(frame);
            }
        } else if flags & SEC_LICENSE_PKT != 0 && !self.licensing_over {
            // Licensing may be unencrypted even at higher levels, but only before the session
            // proper starts.
            if flags & SEC_LICENSE_ENCRYPT != 0 {
                self.encrypt_license = true;
            }
            return Ok(frame);
        } else {
            return Err(Error::Unencrypted);
        };
        let out = McsMessage::SendDataIndication(SendDataIndication {
            initiator_id: indication.initiator_id,
            channel_id: indication.channel_id,
            user_data: payload,
        });
        encode_vec(&X224(out)).map_err(|_| Error::Malformed("re-encoded indication"))
    }

    /// Decrypts a slow-path PDU with SEC_ENCRYPT and returns what IronRDP should see.
    fn decrypted_pdu<'a>(&mut self, data: &'a [u8], flags: u16) -> Result<Cow<'a, [u8]>, Error> {
        let mac = data
            .get(BASIC_HEADER..SIGNED_HEADER)
            .ok_or(Error::Malformed("data signature"))?;
        let cipher = data
            .get(SIGNED_HEADER..)
            .ok_or(Error::Malformed("data signature"))?;
        let plain = self.open(mac, cipher, flags & SEC_SECURE_CHECKSUM != 0)?;
        if flags & SEC_LICENSE_PKT != 0 {
            if flags & SEC_LICENSE_ENCRYPT != 0 {
                self.encrypt_license = true;
            }
        } else {
            self.licensing_over = true;
        }
        if flags & SPECIAL == 0 {
            return Ok(Cow::Owned(plain));
        }
        // Licensing, auto-detect, heartbeat and redirection PDUs keep a basic header that says
        // they are not encrypted any more.
        let mut framed = (flags & !(SEC_ENCRYPT | SEC_SECURE_CHECKSUM))
            .to_le_bytes()
            .to_vec();
        framed.extend([0, 0]);
        framed.extend(plain);
        Ok(Cow::Owned(framed))
    }

    /// Decrypts and checks the MAC.
    fn open(&mut self, mac: &[u8], cipher: &[u8], salted: bool) -> Result<Vec<u8>, Error> {
        let keys = self
            .keys
            .as_mut()
            .ok_or(Error::Malformed("encrypted data before keys"))?;
        let packet = keys.decrypt.total();
        let mut plain = cipher.to_vec();
        keys.decrypt.apply(&mut plain);
        if !constant_time_eq(&keys.mac(&plain, salted.then_some(packet)), mac) {
            plain.zeroize();
            return Err(Error::Mac { packet });
        }
        Ok(plain)
    }

    /// TS_FP_UPDATE_PDU (2.2.9.1.2): remove signature, decrypt, fix the length.
    fn server_fast_path(&mut self, frame: Vec<u8>) -> Result<Vec<u8>, Error> {
        let (header, body) = split_fast_path(&frame)?;
        if header & FP_ENCRYPTED == 0 {
            return if self.info.level == LEVEL_LOW {
                Ok(frame)
            } else {
                Err(Error::Unencrypted)
            };
        }
        let plain = self.open(
            body.get(..8)
                .ok_or(Error::Malformed("fast-path signature"))?,
            body.get(8..)
                .ok_or(Error::Malformed("fast-path signature"))?,
            header & FP_SECURE_CHECKSUM != 0,
        )?;
        self.licensing_over = true;
        join_fast_path(header & !(FP_ENCRYPTED | FP_SECURE_CHECKSUM), &[], &plain)
    }

    /// TS_FP_INPUT_PDU (2.2.8.1.2): everything after the length is signed and encrypted.
    fn client_fast_path(&mut self, frame: Vec<u8>) -> Result<Vec<u8>, Error> {
        let (header, body) = split_fast_path(&frame)?;
        let keys = self
            .keys
            .as_mut()
            .ok_or(Error::Malformed("input before keys"))?;
        let mac = keys.mac(body, None);
        let mut sealed = body.to_vec();
        keys.encrypt.apply(&mut sealed);
        join_fast_path(header | FP_ENCRYPTED, &mac, &sealed)
    }
}

/// Bytes 2 and 3 exist and are zero: the flags-high half of a basic security header, which a
/// Share Control PDU (non-zero `pduType`) cannot have.
fn zero_pair(data: &[u8]) -> bool {
    matches!(data.get(2..4), Some(&[0, 0]))
}

/// Fills `buf` from the operating system's random source through the TLS provider already in
/// the dependency tree.
fn fill_random(buf: &mut [u8]) -> Result<(), Error> {
    rustls::crypto::aws_lc_rs::default_provider()
        .secure_random
        .fill(buf)
        .map_err(|_| Error::Random)
}

/// Compares two MACs without stopping at the first difference.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0_u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn encode_request(initiator: u16, channel: u16, data: Vec<u8>) -> Result<Vec<u8>, Error> {
    let message = McsMessage::SendDataRequest(SendDataRequest {
        initiator_id: initiator,
        channel_id: channel,
        user_data: Cow::Owned(data),
    });
    encode_vec(&X224(message)).map_err(|_| Error::Malformed("outgoing request"))
}

/// Removes `Cookie: mstshash=...\r\n` from an X.224 Connection Request and fixes both lengths.
/// `None` when the frame has no cookie or is not shaped as expected: the frame is then kept.
fn strip_cookie(frame: &[u8]) -> Option<Vec<u8>> {
    const COOKIE: &[u8] = b"Cookie: mstshash=";
    // TPKT (4), X.224 length indicator (1), CR TPDU code (1), dst ref, src ref, class.
    const START: usize = 11;
    if frame.first() != Some(&3)
        || usize::from(u16::from_be_bytes([*frame.get(2)?, *frame.get(3)?])) != frame.len()
        || usize::from(*frame.get(4)?) != frame.len().checked_sub(5)?
        || *frame.get(5)? != 0xe0
        || !frame.get(START..)?.starts_with(COOKIE)
    {
        return None;
    }
    let rest = frame.get(START..)?;
    let end = rest.windows(2).position(|w| w == b"\r\n")?.checked_add(2)?;
    let mut out = Vec::with_capacity(frame.len() - end);
    out.extend_from_slice(frame.get(..START)?);
    out.extend_from_slice(rest.get(end..)?);
    let total = u16::try_from(out.len()).ok()?;
    out.get_mut(2..4)?.copy_from_slice(&total.to_be_bytes());
    *out.get_mut(4)? = u8::try_from(out.len().checked_sub(5)?).ok()?;
    Some(out)
}

#[cfg(any(test, feature = "fuzzing"))]
mod fuzz;
#[cfg(test)]
mod tests;

#[cfg(any(test, feature = "fuzzing"))]
pub(in crate::rdpsec) use fuzz::fuzz;

/// An MCS Send Data Indication from the server, framed for the wire. `None` if it cannot be
/// encoded.
#[cfg(any(test, feature = "fuzzing"))]
fn indication(initiator: u16, channel: u16, data: Vec<u8>) -> Option<Vec<u8>> {
    let message = McsMessage::SendDataIndication(SendDataIndication {
        initiator_id: initiator,
        channel_id: channel,
        user_data: Cow::Owned(data),
    });
    encode_vec(&X224(message)).ok()
}

/// An MCS Send Data Request from the client, framed for the wire. `None` if it cannot be
/// encoded.
#[cfg(any(test, feature = "fuzzing"))]
fn request(initiator: u16, channel: u16, data: Vec<u8>) -> Option<Vec<u8>> {
    encode_request(initiator, channel, data).ok()
}
