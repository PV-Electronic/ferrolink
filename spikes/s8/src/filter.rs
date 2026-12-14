//! The sans-IO security layer: whole frames in, whole frames out.

use std::borrow::Cow;

use ironrdp_core::{decode, encode_vec};
use ironrdp_pdu::mcs::{McsMessage, SendDataIndication, SendDataRequest};
use ironrdp_pdu::x224::X224;

use crate::keys::{SessionKeys, Strength};
use crate::{cert, Error};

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

/// Fast-path header bits 6-7.
const FP_SECURE_CHECKSUM: u8 = 0x40;
const FP_ENCRYPTED: u8 = 0x80;

const LEVEL_NONE: u32 = 0;
const LEVEL_LOW: u32 = 1;
const LEVEL_FIPS: u32 = 4;

/// What the client advertises: 40, 56 and 128 bit. FIPS is not implemented.
pub const ALL_METHODS: u32 = 0x01 | 0x08 | 0x02;

#[derive(Clone, Copy, Debug, Default)]
pub struct Info {
    pub method: u32,
    pub level: u32,
    pub x509: bool,
    /// Packets encrypted / decrypted so far.
    pub sent: u32,
    pub received: u32,
}

pub struct LegacySecurity {
    methods: u32,
    client_frames: u32,
    server_frames: u32,
    info: Info,
    server_random: [u8; 32],
    server_cert: Vec<u8>,
    keys: Option<SessionKeys>,
    io_channel: u16,
    message_channel: Option<u16>,
    encrypt_license: bool,
}

impl LegacySecurity {
    /// `methods`: the `encryptionMethods` to advertise, normally [`ALL_METHODS`].
    pub fn new(methods: u32) -> Self {
        Self {
            methods,
            client_frames: 0,
            server_frames: 0,
            info: Info::default(),
            server_random: [0; 32],
            server_cert: Vec::new(),
            keys: None,
            io_channel: 0,
            message_channel: None,
            encrypt_license: false,
        }
    }

    pub fn info(&self) -> Info {
        let mut info = self.info;
        if let Some(keys) = &self.keys {
            info.sent = keys.encrypt.total();
            info.received = keys.decrypt.total();
        }
        info
    }

    /// One frame from IronRDP. Returns the bytes for the server (one or two frames).
    pub fn client_frame(&mut self, mut frame: Vec<u8>) -> Result<Vec<u8>, Error> {
        let index = self.client_frames;
        self.client_frames = index.saturating_add(1);
        match index {
            // X.224 Connection Request.
            0 => Ok(frame),
            // MCS Connect Initial: advertise our encryption methods.
            1 => {
                let methods = self.methods.to_le_bytes();
                let block = gcc_block(&frame, b"Duca", 0xC002)?;
                frame
                    .get_mut(block..block + 4)
                    .ok_or(Error::Malformed("client security data"))?
                    .copy_from_slice(&methods);
                Ok(frame)
            }
            _ if self.info.level == LEVEL_NONE => Ok(frame),
            _ if frame.first() != Some(&3) => self.client_fast_path(frame),
            _ => self.client_slow_path(frame),
        }
    }

    /// One frame from the server. Returns the frame for IronRDP.
    pub fn server_frame(&mut self, frame: Vec<u8>) -> Result<Vec<u8>, Error> {
        let index = self.server_frames;
        self.server_frames = index.saturating_add(1);
        match index {
            0 => Ok(frame),
            1 => self.connect_response(frame),
            _ if self.info.level == LEVEL_NONE => Ok(frame),
            _ if frame.first() != Some(&3) => self.server_fast_path(frame),
            _ => self.server_slow_path(frame),
        }
    }

    /// Reads SC_SECURITY, then zeroes method and level in place so IronRDP sees no encryption.
    /// The rest of the block is ignored by its decoder, so no length changes.
    fn connect_response(&mut self, mut frame: Vec<u8>) -> Result<Vec<u8>, Error> {
        let security = gcc_block(&frame, b"McDn", 0x0C02)?;
        let method = u32_at(&frame, security)?;
        let level = u32_at(&frame, security + 4)?;
        let network = gcc_block(&frame, b"McDn", 0x0C03)?;
        self.io_channel = u16_at(&frame, network)?;
        if let Ok(message) = gcc_block(&frame, b"McDn", 0x0C04) {
            self.message_channel = Some(u16_at(&frame, message)?);
        }
        self.info.method = method;
        self.info.level = level;
        if method == 0 && level == LEVEL_NONE {
            return Ok(frame);
        }
        if level == LEVEL_FIPS || method == 0x10 {
            return Err(Error::Unsupported("FIPS encryption"));
        }
        if level > LEVEL_FIPS || method & self.methods == 0 || Strength::from_method(method).is_none()
        {
            return Err(Error::Unsupported("encryption method or level"));
        }
        let random_len = u32_at(&frame, security + 8)?;
        let cert_len = u32_at(&frame, security + 12)? as usize;
        if random_len != 32 || cert_len > 0x4000 {
            return Err(Error::Malformed("server security data"));
        }
        let random = frame
            .get(security + 16..security + 48)
            .ok_or(Error::Malformed("server random"))?;
        self.server_random.copy_from_slice(random);
        self.server_cert = frame
            .get(security + 48..security + 48 + cert_len)
            .ok_or(Error::Malformed("server certificate"))?
            .to_vec();
        self.info.x509 = self.server_cert.first() == Some(&2);
        frame[security..security + 8].fill(0);
        Ok(frame)
    }

    fn client_slow_path(&mut self, frame: Vec<u8>) -> Result<Vec<u8>, Error> {
        let Ok(X224(McsMessage::SendDataRequest(request))) =
            decode::<X224<McsMessage<'_>>>(&frame)
        else {
            // MCS domain PDUs carry no security header.
            return Ok(frame);
        };
        let data = request.user_data.as_ref();
        let mut out = Vec::new();
        if self.keys.is_none() {
            // The first data PDU is the Client Info PDU: security commencement comes first.
            out = self.security_exchange(request.initiator_id, request.channel_id)?;
        }

        // IronRDP puts a basic security header on info and licensing PDUs (I/O channel) and on
        // everything on the message channel. Share Control PDUs (pduType is never 0, so bytes
        // 2..4 are not 0) and virtual channel data have none.
        let has_header = Some(request.channel_id) == self.message_channel
            || (request.channel_id == self.io_channel
                && data.len() >= 4
                && data[2..4] == [0, 0]
                && u16::from_le_bytes([data[0], data[1]]) & (SEC_INFO_PKT | SEC_LICENSE_PKT) != 0);
        let (flags, body) = if has_header && data.len() >= 4 {
            (u16::from_le_bytes([data[0], data[1]]), &data[4..])
        } else {
            (0, data)
        };
        if flags & SEC_LICENSE_PKT != 0 && !self.encrypt_license {
            out.extend(frame);
            return Ok(out);
        }
        let keys = self.keys.as_mut().ok_or(Error::Malformed("no session keys"))?;
        let mac = keys.mac(body, None);
        let mut sealed = Vec::with_capacity(body.len() + 12);
        sealed.extend((flags | SEC_ENCRYPT).to_le_bytes());
        sealed.extend([0, 0]);
        sealed.extend(mac);
        sealed.extend_from_slice(body);
        keys.encrypt.apply(&mut sealed[12..]);
        out.extend(encode_request(request.initiator_id, request.channel_id, sealed)?);
        Ok(out)
    }

    /// The Security Exchange PDU (2.2.1.10); creates the session keys.
    fn security_exchange(&mut self, initiator: u16, channel: u16) -> Result<Vec<u8>, Error> {
        let strength = Strength::from_method(self.info.method)
            .ok_or(Error::Unsupported("encryption method"))?;
        let public_key = cert::public_key(&self.server_cert)?;
        let mut client_random = [0; 32];
        getrandom::fill(&mut client_random).map_err(|_| Error::Unsupported("no system RNG"))?;
        let encrypted = public_key.encrypt(&client_random);
        self.keys = Some(SessionKeys::new(
            strength,
            &client_random,
            &self.server_random,
        ));
        client_random.fill(0);
        let mut data = Vec::with_capacity(8 + encrypted.len());
        data.extend((SEC_EXCHANGE_PKT | SEC_LICENSE_ENCRYPT).to_le_bytes());
        data.extend([0, 0]);
        data.extend((encrypted.len() as u32).to_le_bytes());
        data.extend(encrypted);
        encode_request(initiator, channel, data)
    }

    fn server_slow_path(&mut self, frame: Vec<u8>) -> Result<Vec<u8>, Error> {
        let Ok(X224(McsMessage::SendDataIndication(indication))) =
            decode::<X224<McsMessage<'_>>>(&frame)
        else {
            return Ok(frame);
        };
        let data = indication.user_data.as_ref();
        // At ENCRYPTION_LEVEL_LOW the server does not encrypt; its PDUs may carry a plain basic
        // header (flags 0) that IronRDP does not expect. A Share Control PDU cannot start with 0.
        let flags = u16_at(data, 0)?;
        let payload: Cow<'_, [u8]> = if self.info.level == LEVEL_LOW && flags & SEC_ENCRYPT == 0 {
            if flags & !SEC_FLAGSHI_VALID == 0 {
                Cow::Borrowed(data.get(4..).ok_or(Error::Malformed("security header"))?)
            } else {
                return Ok(frame);
            }
        } else if flags & SEC_ENCRYPT != 0 {
            let plain = self.open(
                data.get(4..12).ok_or(Error::Malformed("data signature"))?,
                data.get(12..).ok_or(Error::Malformed("data signature"))?,
                flags & SEC_SECURE_CHECKSUM != 0,
            )?;
            if flags & SEC_LICENSE_PKT != 0 && flags & SEC_LICENSE_ENCRYPT != 0 {
                self.encrypt_license = true;
            }
            if flags & SPECIAL != 0 {
                let mut framed = (flags & !(SEC_ENCRYPT | SEC_SECURE_CHECKSUM))
                    .to_le_bytes()
                    .to_vec();
                framed.extend([0, 0]);
                framed.extend(plain);
                Cow::Owned(framed)
            } else {
                Cow::Owned(plain)
            }
        } else if flags & SPECIAL != 0 {
            // Licensing may be unencrypted even at higher levels.
            if flags & SEC_LICENSE_PKT != 0 && flags & SEC_LICENSE_ENCRYPT != 0 {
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

    /// Decrypts and checks the MAC.
    fn open(&mut self, mac: &[u8], cipher: &[u8], salted: bool) -> Result<Vec<u8>, Error> {
        let keys = self.keys.as_mut().ok_or(Error::Malformed("encrypted data before keys"))?;
        let packet = keys.decrypt.total();
        let mut plain = cipher.to_vec();
        keys.decrypt.apply(&mut plain);
        if keys.mac(&plain, salted.then_some(packet)) != mac {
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
            body.get(..8).ok_or(Error::Malformed("fast-path signature"))?,
            body.get(8..).ok_or(Error::Malformed("fast-path signature"))?,
            header & FP_SECURE_CHECKSUM != 0,
        )?;
        join_fast_path(header & 0x3f, &[], &plain)
    }

    /// TS_FP_INPUT_PDU (2.2.8.1.2): everything after the length is signed and encrypted.
    fn client_fast_path(&mut self, frame: Vec<u8>) -> Result<Vec<u8>, Error> {
        let (header, body) = split_fast_path(&frame)?;
        let keys = self.keys.as_mut().ok_or(Error::Malformed("input before keys"))?;
        let mac = keys.mac(body, None);
        let mut sealed = body.to_vec();
        keys.encrypt.apply(&mut sealed);
        join_fast_path(header | FP_ENCRYPTED, &mac, &sealed)
    }
}

fn split_fast_path(frame: &[u8]) -> Result<(u8, &[u8]), Error> {
    let bad = Error::Malformed("fast-path frame");
    let header = *frame.first().ok_or(bad.clone())?;
    let start = if frame.get(1).ok_or(bad.clone())? & 0x80 == 0 {
        2
    } else {
        3
    };
    Ok((header, frame.get(start..).ok_or(bad)?))
}

fn join_fast_path(header: u8, signature: &[u8], body: &[u8]) -> Result<Vec<u8>, Error> {
    let short = 2 + signature.len() + body.len();
    let mut out = vec![header];
    if short < 0x80 {
        out.push(short as u8);
    } else if short < 0x7fff {
        out.extend((0x8000 | (short + 1) as u16).to_be_bytes());
    } else {
        return Err(Error::Malformed("fast-path length"));
    }
    out.extend_from_slice(signature);
    out.extend_from_slice(body);
    Ok(out)
}

fn encode_request(initiator: u16, channel: u16, data: Vec<u8>) -> Result<Vec<u8>, Error> {
    let message = McsMessage::SendDataRequest(SendDataRequest {
        initiator_id: initiator,
        channel_id: channel,
        user_data: Cow::Owned(data),
    });
    encode_vec(&X224(message)).map_err(|_| Error::Malformed("outgoing request"))
}

fn u16_at(data: &[u8], at: usize) -> Result<u16, Error> {
    match data.get(at..at + 2) {
        Some(&[a, b]) => Ok(u16::from_le_bytes([a, b])),
        _ => Err(Error::Malformed("field")),
    }
}

fn u32_at(data: &[u8], at: usize) -> Result<u32, Error> {
    Ok(u32::from(u16_at(data, at)?) | u32::from(u16_at(data, at + 2)?) << 16)
}

/// Offset of the body of a GCC user data block. `key` is the H.221 key in front of the blocks
/// ("Duca" from the client, "McDn" from the server), followed by a PER length.
fn gcc_block(frame: &[u8], key: &[u8; 4], wanted: u16) -> Result<usize, Error> {
    let bad = Error::Malformed("GCC user data");
    let found = frame.windows(4).position(|w| w == key).ok_or(bad.clone())?;
    let mut at = found + 4;
    at += if frame.get(at).ok_or(bad.clone())? & 0x80 == 0 {
        1
    } else {
        2
    };
    loop {
        let kind = u16_at(frame, at)?;
        let len = usize::from(u16_at(frame, at + 2)?);
        if len < 4 || at + len > frame.len() {
            return Err(bad);
        }
        if kind == wanted {
            return Ok(at + 4);
        }
        at += len;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RANDOM: [u8; 32] = [5; 32];

    fn tpkt(payload: &[u8]) -> Vec<u8> {
        let mut out = vec![3, 0];
        out.extend((payload.len() as u16 + 4).to_be_bytes());
        out.extend(payload);
        out
    }

    fn block(kind: u16, body: &[u8]) -> Vec<u8> {
        let mut out = kind.to_le_bytes().to_vec();
        out.extend((body.len() as u16 + 4).to_le_bytes());
        out.extend(body);
        out
    }

    fn response(method: u32, level: u32) -> Vec<u8> {
        let cert = crate::cert::tests::spec_certificate();
        let mut security = Vec::new();
        for v in [method, level, 32, cert.len() as u32] {
            security.extend(v.to_le_bytes());
        }
        security.extend(RANDOM);
        security.extend(cert);
        let mut blocks = block(0x0C03, &[0xeb, 0x03, 0, 0]);
        blocks.extend(block(0x0C02, &security));
        let mut payload = b"McDn\x81\x00".to_vec();
        payload.extend(blocks);
        tpkt(&payload)
    }

    fn after_response(level: u32) -> LegacySecurity {
        let mut filter = LegacySecurity::new(ALL_METHODS);
        filter.server_frame(tpkt(&[0])).unwrap();
        let patched = filter.server_frame(response(2, level)).unwrap();
        let security = gcc_block(&patched, b"McDn", 0x0C02).unwrap();
        assert_eq!(patched[security..security + 8], [0; 8]);
        filter.client_frames = 2;
        filter
    }

    #[test]
    fn advertises_methods_in_connect_initial() {
        let mut filter = LegacySecurity::new(ALL_METHODS);
        filter.client_frame(tpkt(&[0])).unwrap();
        let mut payload = b"Duca\x0c".to_vec();
        payload.extend(block(0xC002, &[0; 8]));
        let out = filter.client_frame(tpkt(&payload)).unwrap();
        let at = gcc_block(&out, b"Duca", 0xC002).unwrap();
        assert_eq!(out[at..at + 4], [0x0b, 0, 0, 0]);
    }

    #[test]
    fn fips_is_refused() {
        for (method, level) in [(0x10, 4), (0x10, 3), (2, 4), (4, 2)] {
            let mut filter = LegacySecurity::new(ALL_METHODS);
            filter.server_frame(tpkt(&[0])).unwrap();
            assert!(matches!(
                filter.server_frame(response(method, level)),
                Err(Error::Unsupported(_))
            ));
        }
    }

    #[test]
    fn security_exchange_precedes_the_first_data_pdu() {
        let mut filter = after_response(3);
        let info = encode_request(1007, 1003, vec![0x40, 0, 0, 0, b's', b'e', b'c']).unwrap();
        let out = filter.client_frame(info).unwrap();
        let first = usize::from(u16::from_be_bytes([out[2], out[3]]));
        let X224(McsMessage::SendDataRequest(exchange)) =
            decode::<X224<McsMessage<'_>>>(&out[..first]).unwrap()
        else {
            panic!("no exchange PDU");
        };
        assert_eq!(exchange.user_data[..4], [0x01, 0x02, 0, 0]);
        assert_eq!(exchange.user_data.len(), 4 + 4 + 72);
        let X224(McsMessage::SendDataRequest(sealed)) =
            decode::<X224<McsMessage<'_>>>(&out[first..]).unwrap()
        else {
            panic!("no info PDU");
        };
        assert_eq!(sealed.user_data[..2], [0x48, 0]);
        assert_eq!(sealed.user_data.len(), 4 + 8 + 3);
        assert_ne!(&sealed.user_data[12..], b"sec");
    }

    #[test]
    fn fast_path_round_trip_and_tampering() {
        let (c, s) = ([1; 32], RANDOM);
        let mut filter = after_response(3);
        filter.keys = Some(SessionKeys::new(Strength::Bits128, &c, &s));
        let mut server = SessionKeys::server_role(Strength::Bits128, &c, &s);
        filter.server_frames = 2;

        // Client input: server side decrypts and checks the MAC. Both length encodings.
        for len in [3_usize, 200] {
            let body = vec![0x11; len];
            let frame = join_fast_path(0x04, &[], &body).unwrap();
            let sealed = filter.client_frame(frame).unwrap();
            let (header, rest) = split_fast_path(&sealed).unwrap();
            assert_eq!(header, 0x84);
            let mut plain = rest[8..].to_vec();
            server.decrypt.apply(&mut plain);
            assert_eq!(plain, body);
            assert_eq!(rest[..8], server.mac(&plain, None));
        }

        // Server output, plain and salted MAC.
        for salted in [false, true] {
            let body = vec![0x22; 300];
            let mac = server.mac(&body, salted.then_some(server.encrypt.total()));
            let mut cipher = body.clone();
            server.encrypt.apply(&mut cipher);
            let header = FP_ENCRYPTED | if salted { FP_SECURE_CHECKSUM } else { 0 };
            let frame = join_fast_path(header, &mac, &cipher).unwrap();
            let out = filter.server_frame(frame).unwrap();
            assert_eq!(out, join_fast_path(0, &[], &body).unwrap());
        }

        let mut bad = join_fast_path(FP_ENCRYPTED, &[0; 8], &[1, 2, 3]).unwrap();
        assert!(matches!(
            filter.server_frame(bad.clone()),
            Err(Error::Mac { packet: 2 })
        ));
        bad[0] = 0;
        assert_eq!(filter.server_frame(bad), Err(Error::Unencrypted));
    }

    #[test]
    fn unencrypted_data_is_refused_but_licensing_passes() {
        let mut filter = after_response(3);
        filter.server_frames = 2;
        let indication = |data: &[u8]| {
            let message = McsMessage::SendDataIndication(SendDataIndication {
                initiator_id: 1002,
                channel_id: 1003,
                user_data: Cow::Borrowed(data),
            });
            encode_vec(&X224(message)).unwrap()
        };
        let license = indication(&[0x80, 0x82, 0, 0, 0xff]);
        assert_eq!(filter.server_frame(license.clone()), Ok(license));
        assert!(filter.encrypt_license);
        let share = indication(&[20, 0, 0x17, 0, 0, 0]);
        assert_eq!(filter.server_frame(share), Err(Error::Unencrypted));
    }

    #[test]
    fn truncated_server_frames_do_not_panic() {
        let full = response(2, 3);
        for len in 0..full.len() {
            let mut filter = LegacySecurity::new(ALL_METHODS);
            filter.server_frame(tpkt(&[0])).unwrap();
            let _ = filter.server_frame(full[..len].to_vec());
        }
    }
}
