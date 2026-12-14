//! Fuzz entry point: feeds arbitrary bytes through the security layer in three ways.
//!
//! Used by `fuzz/fuzz_targets/frames.rs` and by the in-tree test that replays pseudo-random
//! inputs, so that the parsers are exercised on every `cargo test` without a fuzzer.

use super::{LegacySecurity, SEC_ENCRYPT};
use crate::rdpsec::frame::{frame_len, join_fast_path, FP_ENCRYPTED};
use crate::rdpsec::keys::{SessionKeys, Strength};
use crate::rdpsec::Options;

const CLIENT_RANDOM: [u8; 32] = [0x11; 32];
const SERVER_RANDOM: [u8; 32] = [0x22; 32];

/// Never panics. The first byte selects the mode, the rest is the input.
pub(in crate::rdpsec) fn fuzz(data: &[u8]) {
    let Some((&mode, rest)) = data.split_first() else {
        return;
    };
    let options = Options {
        allow_no_encryption: mode & 0x80 != 0,
        strip_cookie: mode & 0x40 != 0,
        methods: u32::from(mode & 0x0f),
    };
    match mode % 3 {
        0 => raw_frames(options, rest),
        1 => keyed_server_frames(rest),
        _ => keyed_client_frames(rest),
    }
}

/// Splits `data` into frames the way the pump does.
fn frames(mut data: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    while let Ok(Some(len)) = frame_len(data) {
        let Some((frame, rest)) = data.split_at_checked(len) else {
            break;
        };
        out.push(frame.to_vec());
        data = rest;
    }
    out
}

/// Arbitrary frames, alternating server and client, from a fresh connection.
fn raw_frames(options: Options, data: &[u8]) {
    let mut filter = LegacySecurity::new(options);
    for (i, frame) in frames(data).into_iter().enumerate() {
        let ok = if i % 2 == 0 {
            filter.server_frame(frame).is_ok()
        } else {
            filter.client_frame(frame).is_ok()
        };
        if !ok {
            break;
        }
    }
}

/// A filter that already has session keys, as after the Security Exchange.
fn keyed_filter() -> (LegacySecurity, SessionKeys) {
    let mut filter = LegacySecurity::new(Options::default());
    filter.client_frames = 2;
    filter.server_frames = 2;
    filter.info.method = 0x02;
    filter.info.level = 3;
    filter.io_channel = 1003;
    filter.message_channel = Some(1004);
    filter.keys = Some(SessionKeys::new(
        Strength::Bits128,
        &CLIENT_RANDOM,
        &SERVER_RANDOM,
    ));
    let server = SessionKeys::server_role(Strength::Bits128, &CLIENT_RANDOM, &SERVER_RANDOM);
    (filter, server)
}

/// Server frames with valid encryption and MAC around arbitrary plaintext: the filter's own
/// parsing of decrypted data is what is under test. Each chunk is `[kind, len, bytes...]`.
fn keyed_server_frames(data: &[u8]) {
    let (mut filter, mut server) = keyed_filter();
    let mut rest = data;
    while let [kind, len, tail @ ..] = rest {
        let (plain, next) = tail.split_at(usize::from(*len).min(tail.len()));
        rest = next;
        let salted = kind & 0x10 != 0;
        let mac = server.mac(plain, salted.then_some(server.encrypt.total()));
        let mut cipher = plain.to_vec();
        server.encrypt.apply(&mut cipher);
        let frame = if kind & 1 == 0 {
            let mut flags = u16::from(*kind) << 4 | SEC_ENCRYPT;
            if salted {
                flags |= 0x0800;
            }
            let mut user_data = flags.to_le_bytes().to_vec();
            user_data.extend([0, 0]);
            user_data.extend(mac);
            user_data.extend(cipher);
            super::indication(1002, 1003, user_data)
        } else {
            let header = (kind & 0x3f) | FP_ENCRYPTED | if salted { 0x40 } else { 0 };
            join_fast_path(header, &mac, &cipher).ok()
        };
        let Some(frame) = frame else { return };
        if filter.server_frame(frame).is_err() {
            return;
        }
    }
}

/// Client frames from IronRDP shape: MCS send data requests with arbitrary user data, and
/// fast-path input with arbitrary bodies.
fn keyed_client_frames(data: &[u8]) {
    let (mut filter, _server) = keyed_filter();
    let mut rest = data;
    while let [kind, channel, len, tail @ ..] = rest {
        let (body, next) = tail.split_at(usize::from(*len).min(tail.len()));
        rest = next;
        let frame = if kind & 1 == 0 {
            let channel = 1000 + u16::from(*channel % 8);
            super::request(1002, channel, body.to_vec())
        } else {
            join_fast_path(kind & 0x3f & !0x03, &[], body).ok()
        };
        let Some(frame) = frame else { return };
        if filter.client_frame(frame).is_err() {
            return;
        }
    }
}
