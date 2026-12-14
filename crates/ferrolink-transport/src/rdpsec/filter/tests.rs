//! Tests of the sans-IO security layer. A small server model (the same key derivation, played
//! from the other side) checks every byte the layer sends and produces every byte it receives.

use ironrdp_core::decode;
use ironrdp_pdu::mcs::McsMessage;
use ironrdp_pdu::x224::X224;

use super::{
    indication, request, LegacySecurity, SEC_ENCRYPT, SEC_INFO_PKT, SEC_LICENSE_ENCRYPT,
    SEC_LICENSE_PKT, SEC_SECURE_CHECKSUM,
};
use crate::rdpsec::bignum::Big;
use crate::rdpsec::cert::tests::{bytes, spec_certificate, MODULUS, PRIVATE};
use crate::rdpsec::frame::{frame_len, join_fast_path, split_fast_path, FP_ENCRYPTED};
use crate::rdpsec::keys::{SessionKeys, Strength, UPDATE_INTERVAL};
use crate::rdpsec::{Error, Options};

const IO: u16 = 1003;
const MSG: u16 = 1004;
const CHANNEL: u16 = 1005;
const USER: u16 = 1002;
const SERVER_RANDOM: [u8; 32] = [0x5a; 32];

fn tpkt(body: &[u8]) -> Vec<u8> {
    let len = u16::try_from(body.len() + 4).expect("small");
    let mut out = vec![3, 0];
    out.extend(len.to_be_bytes());
    out.extend(body);
    out
}

fn block(kind: u16, body: &[u8]) -> Vec<u8> {
    let mut out = kind.to_le_bytes().to_vec();
    out.extend(u16::try_from(body.len() + 4).expect("small").to_le_bytes());
    out.extend(body);
    out
}

fn connection_request(cookie: Option<&str>) -> Vec<u8> {
    let mut body = vec![0xe0, 0, 0, 0, 0, 0];
    if let Some(user) = cookie {
        body.extend(format!("Cookie: mstshash={user}\r\n").bytes());
    }
    body.extend([1, 0, 8, 0, 0, 0, 0, 0]);
    let mut frame = vec![u8::try_from(body.len()).expect("small")];
    frame.extend(body);
    tpkt(&frame)
}

fn connection_confirm() -> Vec<u8> {
    tpkt(&[2, 0xd0, 0, 0, 0, 0, 0])
}

fn connect_initial() -> Vec<u8> {
    let mut body = vec![2, 0xf0, 0x80, 0x7f, 0x65, 0x82, 0, 0];
    body.extend(b"Duca");
    body.push(0x20);
    body.extend(block(0xc001, &[0; 8]));
    body.extend(block(0xc002, &[0; 8]));
    body.extend(block(0xc003, &[0; 8]));
    tpkt(&body)
}

struct Offer {
    method: u32,
    level: u32,
    random_len: u32,
    cert: Vec<u8>,
}

impl Offer {
    fn good(method: u32) -> Self {
        Self {
            method,
            level: 3,
            random_len: 32,
            cert: spec_certificate(),
        }
    }
}

fn connect_response(offer: &Offer) -> Vec<u8> {
    let mut security = Vec::new();
    security.extend(offer.method.to_le_bytes());
    security.extend(offer.level.to_le_bytes());
    security.extend(offer.random_len.to_le_bytes());
    security.extend(
        u32::try_from(offer.cert.len())
            .expect("small")
            .to_le_bytes(),
    );
    security.extend(SERVER_RANDOM);
    security.extend(&offer.cert);
    let mut body = vec![2, 0xf0, 0x80, 0x7f, 0x66, 0x82, 0, 0];
    body.extend(b"McDn");
    body.push(0x20);
    body.extend(block(0x0c01, &[0; 8]));
    body.extend(block(0x0c02, &security));
    body.extend(block(0x0c03, &[0xeb, 0x03, 0, 0]));
    body.extend(block(0x0c04, &[0xec, 0x03]));
    tpkt(&body)
}

fn strength(method: u32) -> Strength {
    Strength::from_method(method).expect("method")
}

/// The server's end of one connection.
struct Server {
    keys: SessionKeys,
}

/// Runs the handshake up to (not including) the Client Info PDU.
fn handshaken(offer: &Offer, options: Options) -> LegacySecurity {
    let mut filter = LegacySecurity::new(options);
    filter.client_frame(connection_request(None)).expect("cr");
    filter.server_frame(connection_confirm()).expect("cc");
    filter.client_frame(connect_initial()).expect("ci");
    filter
        .server_frame(connect_response(offer))
        .expect("connect response");
    filter
}

fn split_frames(mut data: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    while let Ok(Some(len)) = frame_len(data) {
        let (frame, rest) = data.split_at(len);
        out.push(frame.to_vec());
        data = rest;
    }
    assert!(data.is_empty(), "trailing bytes");
    out
}

fn user_data(frame: &[u8]) -> Vec<u8> {
    match decode::<X224<McsMessage<'_>>>(frame).expect("mcs") {
        X224(McsMessage::SendDataRequest(r)) => r.user_data.into_owned(),
        X224(McsMessage::SendDataIndication(r)) => r.user_data.into_owned(),
        _ => panic!("not send data"),
    }
}

/// Sends the Client Info PDU as IronRDP builds it and returns the server.
fn exchange(filter: &mut LegacySecurity, method: u32, info: &[u8]) -> Server {
    let mut data = SEC_INFO_PKT.to_le_bytes().to_vec();
    data.extend([0, 0]);
    data.extend(info);
    let out = filter
        .client_frame(request(USER, IO, data).expect("frame"))
        .expect("client info");
    let frames = split_frames(&out);
    assert_eq!(frames.len(), 2, "security exchange, then info");
    let exchange = user_data(&frames[0]);
    assert_eq!(u16::from_le_bytes([exchange[0], exchange[1]]) & 1, 1);
    let len = u32::from_le_bytes([exchange[4], exchange[5], exchange[6], exchange[7]]) as usize;
    assert_eq!(len, 72, "modulus plus 8 bytes");
    // Decrypt with the private key of the specification example.
    let n = Big::from_le(&bytes(MODULUS));
    let d = Big::from_le(&bytes(PRIVATE));
    let plain = Big::from_le(&exchange[8..8 + len])
        .modpow_big(&d, &n)
        .expect("rsa")
        .to_le(32);
    let client_random: [u8; 32] = plain.try_into().expect("32 bytes");
    let mut server = Server {
        keys: SessionKeys::server_role(strength(method), &client_random, &SERVER_RANDOM),
    };
    let (flags, body) = server.open_slow(&user_data(&frames[1])).expect("info mac");
    assert_eq!(flags, SEC_INFO_PKT | SEC_ENCRYPT);
    assert_eq!(body, info);
    server
}

impl Server {
    /// Decrypts a client PDU (slow path), checking the MAC. Returns flags and plaintext.
    fn open_slow(&mut self, data: &[u8]) -> Result<(u16, Vec<u8>), Error> {
        let flags = u16::from_le_bytes([data[0], data[1]]);
        assert_ne!(flags & SEC_ENCRYPT, 0);
        let mut plain = data[12..].to_vec();
        self.keys.decrypt.apply(&mut plain);
        if self.keys.mac(&plain, None)[..] != data[4..12] {
            return Err(Error::Mac { packet: 0 });
        }
        Ok((flags, plain))
    }

    fn open_fast(&mut self, frame: &[u8]) -> Result<(u8, Vec<u8>), Error> {
        let (header, rest) = split_fast_path(frame)?;
        assert_ne!(header & FP_ENCRYPTED, 0);
        let mut plain = rest[8..].to_vec();
        self.keys.decrypt.apply(&mut plain);
        if self.keys.mac(&plain, None)[..] != rest[..8] {
            return Err(Error::Mac { packet: 0 });
        }
        Ok((header, plain))
    }

    fn seal_slow(&mut self, flags: u16, plain: &[u8], salted: bool) -> Vec<u8> {
        let count = salted.then(|| self.keys.encrypt.total());
        let mac = self.keys.mac(plain, count);
        let mut cipher = plain.to_vec();
        self.keys.encrypt.apply(&mut cipher);
        let flags = flags | SEC_ENCRYPT | if salted { SEC_SECURE_CHECKSUM } else { 0 };
        let mut data = flags.to_le_bytes().to_vec();
        data.extend([0, 0]);
        data.extend(mac);
        data.extend(cipher);
        data
    }

    fn seal_fast(&mut self, plain: &[u8], salted: bool) -> Vec<u8> {
        let count = salted.then(|| self.keys.encrypt.total());
        let mac = self.keys.mac(plain, count);
        let mut cipher = plain.to_vec();
        self.keys.encrypt.apply(&mut cipher);
        let header = FP_ENCRYPTED | if salted { 0x40 } else { 0 };
        join_fast_path(header, &mac, &cipher).expect("fast path")
    }
}

fn ready(method: u32) -> (LegacySecurity, Server) {
    let mut filter = handshaken(&Offer::good(method), Options::default());
    let server = exchange(&mut filter, method, b"client info");
    (filter, server)
}

fn bits(method: u32) -> u16 {
    match method {
        1 => 40,
        8 => 56,
        _ => 128,
    }
}

#[test]
fn handshake_and_both_directions_for_each_key_size() {
    for method in [0x01, 0x08, 0x02] {
        let (mut filter, mut server) = ready(method);
        assert_eq!(filter.info().method, method);
        assert_eq!(filter.info().key_bits(), bits(method));

        // client to server: virtual channel data, no header from IronRDP
        let out = filter
            .client_frame(request(USER, CHANNEL, b"channel data".to_vec()).expect("frame"))
            .expect("channel");
        let (flags, plain) = server.open_slow(&user_data(&out)).expect("mac");
        assert_eq!(flags, SEC_ENCRYPT);
        assert_eq!(plain, b"channel data");

        // client to server: message channel PDU, which has a header from IronRDP
        let mut data = vec![0, 0, 0, 0];
        data.extend(b"autodetect");
        let out = filter
            .client_frame(request(USER, MSG, data).expect("frame"))
            .expect("message channel");
        let (_, plain) = server.open_slow(&user_data(&out)).expect("mac");
        assert_eq!(plain, b"autodetect");

        // client fast-path input
        let out = filter
            .client_frame(join_fast_path(0x04, &[], &[1, 2, 3]).expect("fp"))
            .expect("fast path");
        let (header, plain) = server.open_fast(&out).expect("fast mac");
        assert_eq!(header & 0x3c, 0x04);
        assert_eq!(plain, [1, 2, 3]);

        // server to client: share control (slow path), plain and salted MAC
        for salted in [false, true] {
            let pdu = [0x12, 0, 0x07, 0, 0xea, 0x03, 1, 2, 3];
            let frame = indication(1002, IO, server.seal_slow(0, &pdu, salted)).expect("frame");
            let out = filter.server_frame(frame).expect("server share control");
            assert_eq!(user_data(&out), pdu);
        }
        // server to client: fast-path output, plain and salted
        for salted in [false, true] {
            let frame = server.seal_fast(&[0x00, 0x04, 0x00, 0xaa, 0xbb, 0xcc], salted);
            let out = filter.server_frame(frame).expect("server fast path");
            assert_eq!(out, [0x00, 8, 0x00, 0x04, 0x00, 0xaa, 0xbb, 0xcc]);
        }
        assert!(filter.info().sent >= 4 && filter.info().received >= 4);
    }
}

#[test]
fn many_input_events_keep_the_event_count_byte_inside_the_signed_part() {
    // More than 15 events: header numEvents is 0 and a count byte follows the length. The
    // layer signs and encrypts everything after the length, as it does for xrdp.
    let (mut filter, mut server) = ready(0x02);
    let mut body = vec![20_u8];
    body.extend([0x01; 40]);
    let out = filter
        .client_frame(join_fast_path(0x00, &[], &body).expect("fp"))
        .expect("fast path");
    assert_eq!(server.open_fast(&out).expect("mac").1, body);
}

#[test]
fn keys_are_replaced_after_4096_packets_in_both_directions() {
    for method in [0x01, 0x08, 0x02] {
        let (mut filter, mut server) = ready(method);
        for i in 0..(2 * UPDATE_INTERVAL + 10) {
            let payload = i.to_le_bytes().to_vec();
            let out = filter
                .client_frame(request(USER, CHANNEL, payload.clone()).expect("frame"))
                .expect("client packet");
            let (_, plain) = server.open_slow(&user_data(&out)).expect("client mac");
            assert_eq!(plain, payload, "method {method:#x} client packet {i}");
            let pdu = [9, 0, 7, 0, 1, 2, 3, 4, 5, i as u8];
            let frame = indication(1002, IO, server.seal_slow(0, &pdu, i % 2 == 0)).expect("frame");
            let out = filter.server_frame(frame).expect("server packet");
            assert_eq!(user_data(&out), pdu, "method {method:#x} server packet {i}");
        }
        assert!(filter.info().sent > 2 * UPDATE_INTERVAL);
        assert!(filter.info().received > 2 * UPDATE_INTERVAL);
    }
}

#[test]
fn licensing_pdus_follow_the_servers_encryption_choice() {
    let (mut filter, mut server) = ready(0x02);
    // An unencrypted licensing PDU with SEC_LICENSE_ENCRYPT_CS is passed on; from then on the
    // client's licensing PDUs are encrypted.
    let mut plain = (SEC_LICENSE_PKT | SEC_LICENSE_ENCRYPT)
        .to_le_bytes()
        .to_vec();
    plain.extend([0, 0, 1, 2, 3, 4]);
    let frame = indication(1002, IO, plain.clone()).expect("frame");
    assert_eq!(
        user_data(&filter.server_frame(frame).expect("license")),
        plain
    );
    let mut client = SEC_LICENSE_PKT.to_le_bytes().to_vec();
    client.extend([0, 0, 9, 9]);
    let out = filter
        .client_frame(request(USER, IO, client).expect("frame"))
        .expect("license reply");
    let (flags, body) = server.open_slow(&user_data(&out)).expect("mac");
    assert_eq!(flags, SEC_LICENSE_PKT | SEC_ENCRYPT);
    assert_eq!(body, [9, 9]);
    // An encrypted licensing PDU keeps a plain header for IronRDP.
    let sealed = server.seal_slow(SEC_LICENSE_PKT, &[7, 7], false);
    let out = user_data(
        &filter
            .server_frame(indication(1002, IO, sealed).expect("frame"))
            .expect("encrypted license"),
    );
    assert_eq!(out, [SEC_LICENSE_PKT.to_le_bytes()[0], 0, 0, 0, 7, 7]);
}

#[test]
fn licensing_stays_plain_when_the_server_did_not_ask_for_encryption() {
    let (mut filter, _server) = ready(0x02);
    let mut plain = SEC_LICENSE_PKT.to_le_bytes().to_vec();
    plain.extend([0, 0, 1]);
    filter
        .server_frame(indication(1002, IO, plain).expect("frame"))
        .expect("license");
    let mut client = SEC_LICENSE_PKT.to_le_bytes().to_vec();
    client.extend([0, 0, 9]);
    let frame = request(USER, IO, client).expect("frame");
    assert_eq!(filter.client_frame(frame.clone()).expect("reply"), frame);
}

fn der(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    match content.len() {
        n if n < 0x80 => out.push(u8::try_from(n).expect("small")),
        n => {
            out.push(0x82);
            out.extend(u16::try_from(n).expect("small").to_be_bytes());
        }
    }
    out.extend(content);
    out
}

/// A minimal X.509 certificate (the signature is not valid) around the key of the specification
/// example, wrapped in the RDP certificate chain structure.
fn x509_chain(n_be: &[u8]) -> Vec<u8> {
    let rsa_oid = der(
        0x06,
        &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01],
    );
    let alg = der(0x30, &[rsa_oid, der(0x05, &[])].concat());
    let mut n = vec![0];
    n.extend(n_be);
    let key = der(0x30, &[der(0x02, &n), der(0x02, &[1, 0, 1])].concat());
    let mut key_bits = vec![0];
    key_bits.extend(key);
    let spki = der(0x30, &[alg.clone(), der(0x03, &key_bits)].concat());
    let name = der(0x30, &[]);
    let time = der(0x17, b"250101000000Z");
    let tbs = der(
        0x30,
        &[
            der(0xa0, &der(0x02, &[2])),
            der(0x02, &[1]),
            alg.clone(),
            name.clone(),
            der(0x30, &[time.clone(), time].concat()),
            name,
            spki,
        ]
        .concat(),
    );
    let cert = der(0x30, &[tbs, alg, der(0x03, &[0, 1, 2, 3])].concat());
    let mut out = 0x8000_0002_u32.to_le_bytes().to_vec();
    out.extend(1_u32.to_le_bytes());
    out.extend(u32::try_from(cert.len()).expect("small").to_le_bytes());
    out.extend(cert);
    out.extend([0; 16]);
    out
}

#[test]
fn x509_certificate_handshake() {
    let n_be: Vec<u8> = bytes(MODULUS).into_iter().rev().collect();
    let offer = Offer {
        cert: x509_chain(&n_be),
        ..Offer::good(0x02)
    };
    let mut filter = handshaken(&offer, Options::default());
    assert!(filter.info().x509);
    let mut server = exchange(&mut filter, 0x02, b"x509 info");
    let out = filter
        .client_frame(request(USER, CHANNEL, b"x".to_vec()).expect("frame"))
        .expect("data");
    assert_eq!(server.open_slow(&user_data(&out)).expect("mac").1, b"x");
}

#[test]
fn the_server_security_data_is_blanked_for_ironrdp() {
    let mut filter = LegacySecurity::new(Options::default());
    filter.client_frame(connection_request(None)).expect("cr");
    filter.server_frame(connection_confirm()).expect("cc");
    filter.client_frame(connect_initial()).expect("ci");
    let response = connect_response(&Offer::good(0x02));
    let out = filter.server_frame(response.clone()).expect("response");
    assert_eq!(out.len(), response.len());
    let at = response
        .windows(8)
        .position(|w| w == [0x02, 0, 0, 0, 3, 0, 0, 0])
        .expect("method");
    assert_eq!(out[at..at + 8], [0; 8]);
    assert_eq!(out[at + 8..], response[at + 8..]);
}

#[test]
fn the_client_offer_is_written_into_the_connect_initial() {
    let mut filter = LegacySecurity::new(Options {
        methods: 0x0b,
        ..Options::default()
    });
    filter.client_frame(connection_request(None)).expect("cr");
    filter.server_frame(connection_confirm()).expect("cc");
    let out = filter.client_frame(connect_initial()).expect("ci");
    let at = out
        .windows(4)
        .position(|w| w == [0x02, 0xc0, 12, 0])
        .expect("block")
        + 4;
    assert_eq!(out[at..at + 4], 0x0b_u32.to_le_bytes());
    assert_eq!(out.len(), connect_initial().len());
}

#[test]
fn routing_cookie_is_removed_and_lengths_are_fixed() {
    let with = connection_request(Some("alice"));
    let without = connection_request(None);
    let mut filter = LegacySecurity::new(Options::default());
    let out = filter.client_frame(with.clone()).expect("cr");
    assert_eq!(out, without);
    assert!(!out.windows(5).any(|w| w == b"alice"));
    // switched off: the frame is untouched
    let mut filter = LegacySecurity::new(Options {
        strip_cookie: false,
        ..Options::default()
    });
    assert_eq!(filter.client_frame(with.clone()).expect("cr"), with);
    // an inconsistent length is passed on unchanged and does not panic
    let mut broken = with;
    broken[4] = 0xff;
    let mut filter = LegacySecurity::new(Options::default());
    assert_eq!(filter.client_frame(broken.clone()).expect("cr"), broken);
}

fn refused(offer: &Offer, options: Options) -> Error {
    let mut filter = LegacySecurity::new(options);
    filter.client_frame(connection_request(None)).expect("cr");
    filter.server_frame(connection_confirm()).expect("cc");
    filter.client_frame(connect_initial()).expect("ci");
    filter
        .server_frame(connect_response(offer))
        .expect_err("must be refused")
}

#[test]
fn fips_is_refused() {
    let offer = Offer {
        level: 4,
        ..Offer::good(0x10)
    };
    assert_eq!(
        refused(&offer, Options::default()),
        Error::Unsupported("FIPS encryption")
    );
    for (method, level) in [(0x10, 3), (0x02, 4)] {
        let offer = Offer {
            level,
            ..Offer::good(method)
        };
        assert!(matches!(
            refused(&offer, Options::default()),
            Error::Unsupported(_)
        ));
    }
}

#[test]
fn a_method_the_client_did_not_offer_is_refused() {
    let options = Options {
        methods: 0x01,
        ..Options::default()
    };
    for method in [0x02, 0x08] {
        assert!(matches!(
            refused(&Offer::good(method), options),
            Error::Unsupported(_)
        ));
    }
}

#[test]
fn inconsistent_or_unknown_methods_and_levels_are_refused() {
    for (method, level) in [
        (0x02, 0),
        (0, 3),
        (0x04, 3),
        (0x03, 3),
        (0x02, 5),
        (0x02, u32::MAX),
        (0x8000_0002, 3),
    ] {
        let offer = Offer {
            level,
            ..Offer::good(method)
        };
        assert!(
            matches!(refused(&offer, Options::default()), Error::Unsupported(_)),
            "{method:#x} {level}"
        );
    }
}

#[test]
fn no_encryption_is_refused_unless_allowed() {
    let offer = Offer {
        level: 0,
        ..Offer::good(0)
    };
    assert_eq!(refused(&offer, Options::default()), Error::NoEncryption);
    let allow = Options {
        allow_no_encryption: true,
        ..Options::default()
    };
    let mut filter = handshaken(&offer, allow);
    let frame = request(USER, CHANNEL, b"plain".to_vec()).expect("frame");
    assert_eq!(filter.client_frame(frame.clone()).expect("pass"), frame);
    let frame = indication(1002, CHANNEL, b"plain".to_vec()).expect("frame");
    assert_eq!(filter.server_frame(frame.clone()).expect("pass"), frame);
}

#[test]
fn hostile_security_data_is_refused() {
    let good = || Offer::good(0x02);
    let cases: Vec<Offer> = vec![
        Offer {
            random_len: 31,
            ..good()
        },
        Offer {
            random_len: 33,
            ..good()
        },
        Offer {
            random_len: u32::MAX,
            ..good()
        },
        Offer {
            cert: vec![],
            ..good()
        },
        Offer {
            cert: vec![1, 0, 0, 0],
            ..good()
        },
        Offer {
            cert: vec![9; 40_000],
            ..good()
        },
        Offer {
            cert: vec![0xff; 100],
            ..good()
        },
    ];
    for (i, offer) in cases.iter().enumerate() {
        let error = refused(offer, Options::default());
        assert!(
            matches!(error, Error::Malformed(_) | Error::Certificate(_)),
            "case {i}: {error:?}"
        );
    }
}

#[test]
fn a_truncated_connect_response_is_refused_at_every_length() {
    let full = connect_response(&Offer::good(0x02));
    // The last block (message channel, 6 bytes) is optional.
    for len in 0..full.len() - 6 {
        let mut filter = LegacySecurity::new(Options::default());
        filter.client_frame(connection_request(None)).expect("cr");
        filter.server_frame(connection_confirm()).expect("cc");
        filter.client_frame(connect_initial()).expect("ci");
        // The pump never hands over a short frame; the layer must still not panic or accept.
        assert!(
            filter.server_frame(full[..len].to_vec()).is_err(),
            "length {len}"
        );
    }
}

#[test]
fn a_bad_mac_from_the_server_is_an_error() {
    for fast in [false, true] {
        let (mut filter, mut server) = ready(0x02);
        let frame = if fast {
            let mut f = server.seal_fast(&[0, 3, 0, 1], false);
            let last = f.len() - 1;
            f[last] ^= 1;
            f
        } else {
            let mut d = server.seal_slow(0, &[9, 0, 7, 0, 1], false);
            d[5] ^= 0x80;
            indication(1002, IO, d).expect("frame")
        };
        assert_eq!(
            filter.server_frame(frame),
            Err(Error::Mac { packet: 0 }),
            "fast {fast}"
        );
    }
}

#[test]
fn a_replayed_server_packet_is_an_error() {
    let (mut filter, mut server) = ready(0x02);
    let frame = indication(1002, IO, server.seal_slow(0, &[9, 0, 7, 0, 1], false)).expect("frame");
    assert!(filter.server_frame(frame.clone()).is_ok());
    assert!(matches!(
        filter.server_frame(frame),
        Err(Error::Mac { packet: 1 })
    ));
}

#[test]
fn unencrypted_data_at_a_level_that_requires_encryption_is_an_error() {
    let (mut filter, _server) = ready(0x02);
    let frame = indication(1002, IO, vec![0, 0, 0, 0, 1, 2, 3]).expect("frame");
    assert_eq!(filter.server_frame(frame), Err(Error::Unencrypted));
    assert_eq!(
        filter.server_frame(join_fast_path(0, &[], &[1, 2]).expect("fp")),
        Err(Error::Unencrypted)
    );
    // A licensing PDU is only tolerated before the session proper has started.
    let (mut filter, mut server) = ready(0x02);
    let ok = indication(1002, IO, server.seal_slow(0, &[9, 0, 7, 0, 1], false)).expect("frame");
    filter.server_frame(ok).expect("session data");
    let mut license = SEC_LICENSE_PKT.to_le_bytes().to_vec();
    license.extend([0, 0, 1]);
    assert_eq!(
        filter.server_frame(indication(1002, IO, license).expect("frame")),
        Err(Error::Unencrypted)
    );
}

#[test]
fn level_low_accepts_plain_server_data_and_still_encrypts_the_client() {
    let offer = Offer {
        level: 1,
        ..Offer::good(0x02)
    };
    let mut filter = handshaken(&offer, Options::default());
    let mut server = exchange(&mut filter, 0x02, b"info");
    let pdu = vec![9, 0, 7, 0, 1, 2, 3];
    let frame = indication(1002, IO, pdu.clone()).expect("frame");
    assert_eq!(filter.server_frame(frame.clone()).expect("plain"), frame);
    // an empty basic security header, which IronRDP does not expect, is removed
    let mut with = vec![0, 0, 0, 0];
    with.extend(&pdu);
    let out = filter
        .server_frame(indication(1002, IO, with).expect("frame"))
        .expect("header removed");
    assert_eq!(user_data(&out), pdu);
    let fp = join_fast_path(0, &[], &[1, 2, 3]).expect("fp");
    assert_eq!(filter.server_frame(fp.clone()).expect("fp"), fp);
    let out = filter
        .client_frame(request(USER, CHANNEL, b"secret".to_vec()).expect("frame"))
        .expect("data");
    assert_eq!(
        server.open_slow(&user_data(&out)).expect("mac").1,
        b"secret"
    );
}

#[test]
fn client_frames_are_never_forwarded_unclassified() {
    let (mut filter, _server) = ready(0x02);
    assert!(filter
        .client_frame(tpkt(&[2, 0xf0, 0x80, 0xff, 0xff, 0xff]))
        .is_err());
    // an MCS domain PDU (disconnect provider ultimatum) passes without a header
    let ultimatum = tpkt(&[2, 0xf0, 0x80, 0x21, 0x80]);
    assert_eq!(
        filter.client_frame(ultimatum.clone()).expect("domain"),
        ultimatum
    );
}

#[test]
fn data_before_the_server_response_is_refused() {
    let mut filter = LegacySecurity::new(Options::default());
    filter.client_frame(connection_request(None)).expect("cr");
    filter.client_frame(connect_initial()).expect("ci");
    assert!(filter
        .client_frame(tpkt(&[2, 0xf0, 0x80, 0x21, 0x80]))
        .is_err());
}

#[test]
fn encrypted_data_before_keys_exist_is_an_error() {
    let mut filter = handshaken(&Offer::good(0x02), Options::default());
    let mut data = SEC_ENCRYPT.to_le_bytes().to_vec();
    data.extend([0; 14]);
    assert!(filter
        .server_frame(indication(1002, IO, data).expect("frame"))
        .is_err());
    let fast = join_fast_path(FP_ENCRYPTED, &[0; 8], &[1, 2]).expect("fp");
    assert!(filter.server_frame(fast).is_err());
    assert!(filter
        .client_frame(join_fast_path(4, &[], &[1]).expect("fp"))
        .is_err());
}

#[test]
fn malformed_server_frames_after_keys_do_not_panic() {
    let (mut filter, _server) = ready(0x02);
    for data in [
        vec![],
        vec![8],
        vec![8, 0],
        vec![8, 0, 0, 0],
        vec![8, 0, 0, 0, 1, 2, 3],
    ] {
        let frame = indication(1002, IO, data).expect("frame");
        assert!(filter.server_frame(frame).is_err());
    }
    for body in [vec![], vec![1; 7], vec![1; 8]] {
        let fp = join_fast_path(FP_ENCRYPTED, &[], &body).expect("fp");
        assert!(filter.server_frame(fp).is_err());
    }
    assert!(filter.server_frame(tpkt(&[2, 0xf0])).is_err());
    assert!(filter.client_frame(tpkt(&[2, 0xf0])).is_err());
}

#[test]
fn replaying_pseudo_random_input_never_panics() {
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    for _ in 0..3000 {
        let len = (next() % 300) as usize;
        let data: Vec<u8> = (0..len).map(|_| next() as u8).collect();
        super::fuzz(&data);
    }
    for mode in 0..=255_u8 {
        let mut data = vec![mode];
        data.extend(connect_response(&Offer::good(0x02)));
        super::fuzz(&data);
        let mut data = vec![mode, 3, 2, 8, 0, 0, 0, 1, 1, 0, 1];
        data.extend(connect_initial());
        super::fuzz(&data);
    }
}
