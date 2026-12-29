//! Protocol tests against an in-process fake server over an in-memory duplex stream.

use std::sync::Arc;
use std::time::Duration;

use aes::cipher::{Array, BlockCipherDecrypt, KeyInit};
use ferrolink_session::{
    DisconnectReason, Framebuffer, InputEvent, Rect, SessionCommand, SessionEvent,
};
use flate2::{Compress, Compression, FlushCompress};
use md5::{Digest, Md5};
use num_bigint::BigUint;
use parking_lot::Mutex;
use secrecy::SecretString;
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};
use tokio::sync::mpsc::UnboundedSender;

use crate::config::{KeyMapping, VncConfig};
use crate::emit::Emitter;
use crate::messages::{ENC_COPYRECT, ENC_CURSOR, ENC_DESKTOP_SIZE, ENC_RAW, ENC_ZRLE};
use crate::session::{run_on, Link};

struct Client {
    commands: UnboundedSender<SessionCommand>,
    events: crossbeam_channel::Receiver<SessionEvent>,
    fb: Arc<Mutex<Framebuffer>>,
}

fn config(username: &str, password: &str) -> VncConfig {
    VncConfig {
        host: "fake.test".to_owned(),
        port: 5900,
        username: username.to_owned(),
        password: SecretString::from(password.to_owned()),
        keys: KeyMapping::default(),
        shared: true,
        wake_ui: Arc::new(|| {}),
    }
}

fn start(cfg: VncConfig, stream: DuplexStream) -> Client {
    let (commands, command_rx) = tokio::sync::mpsc::unbounded_channel();
    let (tx, events) = crossbeam_channel::unbounded();
    let fb = Arc::new(Mutex::new(Framebuffer::new(0, 0)));
    let link = Link {
        commands: command_rx,
        emitter: Emitter::new(tx, Arc::clone(&cfg.wake_ui)),
        fb: Arc::clone(&fb),
    };
    tokio::spawn(async move { run_on(stream, &cfg, link).await });
    Client {
        commands,
        events,
        fb,
    }
}

/// Next event, waiting without blocking the runtime.
async fn next(client: &Client) -> SessionEvent {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            match client.events.try_recv() {
                Ok(event) => return event,
                Err(crossbeam_channel::TryRecvError::Empty) => {
                    tokio::time::sleep(Duration::from_millis(2)).await;
                }
                Err(crossbeam_channel::TryRecvError::Disconnected) => {
                    panic!("event channel closed")
                }
            }
        }
    })
    .await
    .expect("event within 5 s")
}

async fn next_disconnect(client: &Client) -> DisconnectReason {
    loop {
        if let SessionEvent::Disconnected(reason) = next(client).await {
            return reason;
        }
    }
}

/// Server side of a no-password handshake, through the client's first requests.
async fn fake_none_handshake(s: &mut DuplexStream, width: u16, height: u16) {
    s.write_all(b"RFB 003.889\n").await.expect("version");
    let mut version = [0u8; 12];
    s.read_exact(&mut version).await.expect("client version");
    assert_eq!(&version, b"RFB 003.008\n");
    s.write_all(&[1, 1]).await.expect("security types");
    let mut chosen = [0u8; 1];
    s.read_exact(&mut chosen).await.expect("chosen");
    assert_eq!(chosen[0], 1);
    s.write_all(&0u32.to_be_bytes()).await.expect("result");
    let mut shared = [0u8; 1];
    s.read_exact(&mut shared).await.expect("client init");
    let mut init = Vec::new();
    init.extend_from_slice(&width.to_be_bytes());
    init.extend_from_slice(&height.to_be_bytes());
    init.extend_from_slice(&[0u8; 16]);
    init.extend_from_slice(&4u32.to_be_bytes());
    init.extend_from_slice(b"fake");
    s.write_all(&init).await.expect("server init");
    // SetPixelFormat, SetEncodings, then the first FramebufferUpdateRequest.
    let mut pf = [0u8; 20];
    s.read_exact(&mut pf).await.expect("pixel format");
    assert_eq!(pf[0], 0);
    let mut enc = [0u8; 4];
    s.read_exact(&mut enc).await.expect("encodings header");
    let count = usize::from(u16::from_be_bytes([enc[2], enc[3]]));
    let mut list = vec![0u8; count * 4];
    s.read_exact(&mut list).await.expect("encodings");
    let mut request = [0u8; 10];
    s.read_exact(&mut request).await.expect("first request");
    assert_eq!(request[0], 3);
    assert_eq!(request[1], 0, "first request is not incremental");
}

async fn read_request(s: &mut DuplexStream) {
    let mut request = [0u8; 10];
    s.read_exact(&mut request).await.expect("request");
    assert_eq!(request[0], 3);
    assert_eq!(request[1], 1, "later requests are incremental");
}

/// Writes a FramebufferUpdate header with the given rectangles. Payloads follow the headers.
async fn update(s: &mut DuplexStream, rects: &[(Rect, i32, Vec<u8>)]) {
    let mut out = vec![0u8, 0];
    out.extend_from_slice(&u16::try_from(rects.len()).unwrap_or(0).to_be_bytes());
    for (rect, encoding, payload) in rects {
        for value in [rect.x, rect.y, rect.w, rect.h] {
            out.extend_from_slice(&value.to_be_bytes());
        }
        out.extend_from_slice(&encoding.to_be_bytes());
        out.extend_from_slice(payload);
    }
    s.write_all(&out).await.expect("update");
}

fn rect(x: u16, y: u16, w: u16, h: u16) -> Rect {
    Rect { x, y, w, h }
}

/// Compresses `data` on the connection's zlib stream and finishes with a sync flush.
fn deflate(z: &mut Compress, data: &[u8]) -> Vec<u8> {
    let base = z.total_in();
    let mut out = Vec::new();
    loop {
        let consumed = usize::try_from(z.total_in() - base).unwrap_or(0);
        out.reserve(256);
        let spare = out.capacity() - out.len();
        let before = out.len();
        z.compress_vec(&data[consumed..], &mut out, FlushCompress::Sync)
            .expect("deflate");
        let produced = out.len() - before;
        let consumed = usize::try_from(z.total_in() - base).unwrap_or(0);
        if consumed == data.len() && produced < spare {
            return out;
        }
    }
}

/// A ZRLE rectangle payload: u32 length and the compressed block.
fn zrle_payload(z: &mut Compress, tile_data: &[u8]) -> Vec<u8> {
    let block = deflate(z, tile_data);
    let mut out = u32::try_from(block.len())
        .unwrap_or(0)
        .to_be_bytes()
        .to_vec();
    out.extend_from_slice(&block);
    out
}

fn pixel(fb: &Framebuffer, x: usize, y: usize) -> [u8; 4] {
    let i = (y * usize::from(fb.width) + x) * 4;
    [
        fb.pixels[i],
        fb.pixels[i + 1],
        fb.pixels[i + 2],
        fb.pixels[i + 3],
    ]
}

#[tokio::test]
async fn version_below_3_7_is_rejected() {
    let (client_io, mut server) = tokio::io::duplex(4096);
    let client = start(config("", ""), client_io);
    server.write_all(b"RFB 003.003\n").await.expect("version");
    assert!(matches!(
        next_disconnect(&client).await,
        DisconnectReason::Protocol(_)
    ));
}

#[tokio::test]
async fn session_draws_every_encoding_on_one_zlib_stream() {
    let (client_io, mut server) = tokio::io::duplex(1 << 20);
    let client = start(config("", ""), client_io);
    fake_none_handshake(&mut server, 64, 8).await;

    // Raw 2x2 at the origin: R,G,B,pad per pixel.
    let raw: Vec<u8> = (1u8..=4).flat_map(|v| [v, v, v, 0]).collect();
    update(&mut server, &[(rect(0, 0, 2, 2), ENC_RAW, raw)]).await;
    read_request(&mut server).await;

    // CopyRect: the 2x2 at the origin goes to (2, 0).
    let src = [0u8, 0, 0, 0];
    update(
        &mut server,
        &[(rect(2, 0, 2, 2), ENC_COPYRECT, src.to_vec())],
    )
    .await;
    read_request(&mut server).await;

    // Five ZRLE rectangles, one per tile family, in one update.
    let mut z = Compress::new(Compression::default(), true);
    let solid = vec![1u8, 10, 20, 30];
    let mut packed = vec![2u8, 200, 0, 0, 0, 200, 0];
    packed.extend_from_slice(&[0x60; 4]);
    let plain = vec![128u8, 10, 10, 10, 9, 20, 20, 20, 5];
    let palette = vec![130u8, 0, 0, 255, 255, 255, 0, 0x00, 0x81, 14];
    let mut raw_tile = vec![0u8];
    for i in 0..16u8 {
        raw_tile.extend_from_slice(&[i * 10, 5, 7]);
    }
    let tiles = [solid, packed, plain, palette, raw_tile];
    let rects: Vec<(Rect, i32, Vec<u8>)> = tiles
        .iter()
        .enumerate()
        .map(|(k, tile)| {
            let x = u16::try_from(4 * k).unwrap_or(0);
            (rect(x, 4, 4, 4), ENC_ZRLE, zrle_payload(&mut z, tile))
        })
        .collect();
    update(&mut server, &rects).await;
    read_request(&mut server).await;

    // A second ZRLE update on the same stream.
    let last = vec![1u8, 1, 2, 3];
    let payload = zrle_payload(&mut z, &last);
    update(&mut server, &[(rect(20, 4, 4, 4), ENC_ZRLE, payload)]).await;
    read_request(&mut server).await;

    // Wait until the last rectangle is on screen.
    let fb = Arc::clone(&client.fb);
    tokio::time::timeout(Duration::from_secs(5), async {
        while pixel(&fb.lock(), 20, 4) != [1, 2, 3, 255] {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    })
    .await
    .expect("last rectangle drawn");

    let fb = {
        let guard = client.fb.lock();
        Framebuffer {
            width: guard.width,
            height: guard.height,
            pixels: guard.pixels.clone(),
        }
    };
    assert_eq!((fb.width, fb.height), (64, 8));
    assert_eq!(pixel(&fb, 0, 0), [1, 1, 1, 255]);
    assert_eq!(pixel(&fb, 2, 0), [1, 1, 1, 255], "copy of (0,0)");
    assert_eq!(pixel(&fb, 3, 0), [2, 2, 2, 255], "copy of (1,0)");
    assert_eq!(pixel(&fb, 2, 1), [3, 3, 3, 255], "copy of (0,1)");
    assert_eq!(pixel(&fb, 0, 4), [10, 20, 30, 255], "solid");
    assert_eq!(pixel(&fb, 4, 4), [200, 0, 0, 255], "packed index 0");
    assert_eq!(pixel(&fb, 5, 4), [0, 200, 0, 255], "packed index 1");
    assert_eq!(pixel(&fb, 8, 4), [10, 10, 10, 255], "plain run");
    assert_eq!(pixel(&fb, 10, 3 + 1), [10, 10, 10, 255], "plain run, row 1");
    assert_eq!(pixel(&fb, 8 + 2, 6), [20, 20, 20, 255], "plain run end");
    assert_eq!(pixel(&fb, 12, 4), [0, 0, 255, 255], "palette rle first");
    assert_eq!(pixel(&fb, 13, 4), [255, 255, 0, 255], "palette rle run");
    assert_eq!(pixel(&fb, 16 + 3, 4 + 3), [150, 5, 7, 255], "raw tile");
    drop(fb);

    client
        .commands
        .send(SessionCommand::Disconnect)
        .expect("disconnect");
    assert_eq!(next_disconnect(&client).await, DisconnectReason::User);
}

#[tokio::test]
async fn desktop_size_and_cursor_events() {
    let (client_io, mut server) = tokio::io::duplex(1 << 16);
    let client = start(config("", ""), client_io);
    fake_none_handshake(&mut server, 64, 8).await;

    // Cursor 2x2 with hotspot (1, 1); mask: only the first pixel is opaque.
    let mut cursor = vec![9u8, 8, 7, 0, 1, 2, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    cursor.extend_from_slice(&[0b1000_0000, 0b1000_0000]);
    update(&mut server, &[(rect(1, 1, 2, 2), ENC_CURSOR, cursor)]).await;
    read_request(&mut server).await;
    let shape = loop {
        if let SessionEvent::PointerShape { rgba, hotspot, .. } = next(&client).await {
            break (rgba, hotspot);
        }
    };
    assert_eq!(shape.1, (1, 1));
    assert_eq!(&shape.0[..4], &[9, 8, 7, 0xFF]);
    assert_eq!(&shape.0[4..8], &[1, 2, 3, 0]);

    // Desktop size 32x16.
    update(
        &mut server,
        &[(rect(0, 0, 32, 16), ENC_DESKTOP_SIZE, Vec::new())],
    )
    .await;
    loop {
        if let SessionEvent::Resized { width, height } = next(&client).await {
            assert_eq!((width, height), (32, 16));
            break;
        }
    }
    assert_eq!(client.fb.lock().pixels.len(), 32 * 16 * 4);
    // After a size change the next request asks for the whole screen.
    let mut request = [0u8; 10];
    server.read_exact(&mut request).await.expect("request");
    assert_eq!(request[1], 0);
    assert_eq!(&request[6..10], &[0, 32, 0, 16]);
}

#[tokio::test]
async fn apple_login_encrypts_the_credentials() {
    let (client_io, mut server) = tokio::io::duplex(1 << 16);
    let client = start(config("alice", "hunter2"), client_io);
    let prime = (BigUint::from(1u8) << 521u32) - BigUint::from(1u8);
    let generator = BigUint::from(2u8);
    let server_secret = BigUint::from_bytes_be(&[0x5A; 66]);
    let server_public = generator.modpow(&server_secret, &prime);
    let prime_bytes = prime.to_bytes_be();
    let public_bytes = padded(&server_public, 66);

    let fake = tokio::spawn(async move {
        server.write_all(b"RFB 003.008\n").await.expect("version");
        let mut version = [0u8; 12];
        server
            .read_exact(&mut version)
            .await
            .expect("client version");
        server.write_all(&[1, 30]).await.expect("types");
        let mut chosen = [0u8; 1];
        server.read_exact(&mut chosen).await.expect("chosen");
        assert_eq!(chosen[0], 30);
        server.write_all(&2u16.to_be_bytes()).await.expect("gen");
        server.write_all(&66u16.to_be_bytes()).await.expect("len");
        server
            .write_all(&padded_bytes(&prime_bytes, 66))
            .await
            .expect("prime");
        server.write_all(&public_bytes).await.expect("public");
        let mut cipher = [0u8; 128];
        server.read_exact(&mut cipher).await.expect("cipher");
        let mut client_public = [0u8; 66];
        server
            .read_exact(&mut client_public)
            .await
            .expect("client public");
        let shared = BigUint::from_bytes_be(&client_public).modpow(&server_secret, &prime);
        let key: [u8; 16] = Md5::digest(padded(&shared, 66)).into();
        let aes = aes::Aes128::new(&Array::from(key));
        for chunk in cipher.as_chunks_mut::<16>().0.iter_mut() {
            let mut block = [0u8; 16];
            block.copy_from_slice(chunk);
            let mut block = Array::from(block);
            aes.decrypt_block(&mut block);
            let plain: [u8; 16] = block.into();
            chunk.copy_from_slice(&plain);
        }
        server.write_all(&0u32.to_be_bytes()).await.expect("result");
        let mut shared_flag = [0u8; 1];
        server
            .read_exact(&mut shared_flag)
            .await
            .expect("client init");
        let mut init = Vec::new();
        init.extend_from_slice(&4u16.to_be_bytes());
        init.extend_from_slice(&4u16.to_be_bytes());
        init.extend_from_slice(&[0u8; 16]);
        init.extend_from_slice(&0u32.to_be_bytes());
        server.write_all(&init).await.expect("init");
        cipher
    });

    let auth = loop {
        if let SessionEvent::Connected { security, .. } = next(&client).await {
            break security.auth;
        }
    };
    assert_eq!(auth, "Apple account");
    let cipher = fake.await.expect("fake server");
    let user = &cipher[..64];
    let pass = &cipher[64..];
    assert_eq!(&user[..5], b"alice");
    assert_eq!(user[5], 0);
    assert_eq!(&pass[..7], b"hunter2");
    assert_eq!(pass[7], 0);
}

#[tokio::test]
async fn refused_apple_login_names_the_server_facts() {
    let (client_io, mut server) = tokio::io::duplex(1 << 16);
    let client = start(config("alice", "hunter2"), client_io);
    let fake = tokio::spawn(async move {
        server.write_all(b"RFB 003.008\n").await.expect("version");
        let mut version = [0u8; 12];
        server
            .read_exact(&mut version)
            .await
            .expect("client version");
        server.write_all(&[3, 1, 2, 30]).await.expect("types");
        let mut chosen = [0u8; 1];
        server.read_exact(&mut chosen).await.expect("chosen");
        assert_eq!(chosen[0], 30);
        server.write_all(&2u16.to_be_bytes()).await.expect("gen");
        server.write_all(&64u16.to_be_bytes()).await.expect("len");
        server.write_all(&[0xFF; 64]).await.expect("prime");
        server
            .write_all(&padded_bytes(&[3], 64))
            .await
            .expect("public");
        let mut answer = [0u8; 192];
        server.read_exact(&mut answer).await.expect("answer");
        server.write_all(&1u32.to_be_bytes()).await.expect("result");
        let reason = b"Authentication failed.";
        let len = u32::try_from(reason.len()).expect("length");
        server.write_all(&len.to_be_bytes()).await.expect("len");
        server.write_all(reason).await.expect("reason");
    });
    let reason = next_disconnect(&client).await;
    fake.await.expect("fake server");
    assert_eq!(
        reason,
        DisconnectReason::AuthFailed(
            "Authentication failed. (method 30, key 64 bytes, generator 2, server offered [1, 2, 30])"
                .to_owned()
        )
    );
}

#[tokio::test]
async fn vnc_password_challenge_uses_des() {
    let (client_io, mut server) = tokio::io::duplex(1 << 16);
    let client = start(config("", "secret"), client_io);
    let challenge: [u8; 16] = std::array::from_fn(|i| u8::try_from(i * 7).unwrap_or(0));
    let fake = tokio::spawn(async move {
        server.write_all(b"RFB 003.008\n").await.expect("version");
        let mut version = [0u8; 12];
        server
            .read_exact(&mut version)
            .await
            .expect("client version");
        server.write_all(&[1, 2]).await.expect("types");
        let mut chosen = [0u8; 1];
        server.read_exact(&mut chosen).await.expect("chosen");
        assert_eq!(chosen[0], 2);
        server.write_all(&challenge).await.expect("challenge");
        let mut response = [0u8; 16];
        server.read_exact(&mut response).await.expect("response");
        server.write_all(&0u32.to_be_bytes()).await.expect("result");
        let mut shared_flag = [0u8; 1];
        server
            .read_exact(&mut shared_flag)
            .await
            .expect("client init");
        let mut init = Vec::new();
        init.extend_from_slice(&4u16.to_be_bytes());
        init.extend_from_slice(&4u16.to_be_bytes());
        init.extend_from_slice(&[0u8; 16]);
        init.extend_from_slice(&0u32.to_be_bytes());
        server.write_all(&init).await.expect("init");
        response
    });
    let auth = loop {
        if let SessionEvent::Connected { security, .. } = next(&client).await {
            break security.auth;
        }
    };
    assert_eq!(auth, "VNC password");
    let response = fake.await.expect("fake server");
    let expected = crate::auth::des_response(b"secret", &challenge);
    assert_eq!(response, expected);
}

#[tokio::test]
async fn oversize_clipboard_is_a_protocol_error() {
    let (client_io, mut server) = tokio::io::duplex(1 << 16);
    let client = start(config("", ""), client_io);
    fake_none_handshake(&mut server, 8, 8).await;
    let mut header = vec![3u8, 0, 0, 0];
    header.extend_from_slice(&(2u32 * 1024 * 1024).to_be_bytes());
    server.write_all(&header).await.expect("cut text");
    assert!(matches!(
        next_disconnect(&client).await,
        DisconnectReason::Protocol(_)
    ));
}

#[tokio::test]
async fn oversize_zrle_block_is_rejected_before_allocation() {
    let (client_io, mut server) = tokio::io::duplex(1 << 16);
    let client = start(config("", ""), client_io);
    fake_none_handshake(&mut server, 8, 8).await;
    let mut out = vec![0u8, 0, 0, 1];
    out.extend_from_slice(&rect_bytes(rect(0, 0, 4, 4), ENC_ZRLE));
    out.extend_from_slice(&(33u32 * 1024 * 1024).to_be_bytes());
    server.write_all(&out).await.expect("update");
    assert!(matches!(
        next_disconnect(&client).await,
        DisconnectReason::Protocol(_)
    ));
}

#[tokio::test]
async fn rectangle_outside_the_framebuffer_is_a_protocol_error() {
    let (client_io, mut server) = tokio::io::duplex(1 << 16);
    let client = start(config("", ""), client_io);
    fake_none_handshake(&mut server, 8, 8).await;
    update(&mut server, &[(rect(6, 0, 4, 1), ENC_RAW, vec![0u8; 16])]).await;
    assert!(matches!(
        next_disconnect(&client).await,
        DisconnectReason::Protocol(_)
    ));
}

#[tokio::test]
async fn truncated_update_ends_the_session_without_panic() {
    let (client_io, mut server) = tokio::io::duplex(1 << 16);
    let client = start(config("", ""), client_io);
    fake_none_handshake(&mut server, 8, 8).await;
    // Header says one rectangle; the server closes before sending it.
    server
        .write_all(&[0, 0, 0, 1, 0, 0])
        .await
        .expect("partial");
    drop(server);
    assert!(matches!(
        next_disconnect(&client).await,
        DisconnectReason::ServerClosed(_)
    ));
}

fn rect_bytes(rect: Rect, encoding: i32) -> Vec<u8> {
    let mut out = Vec::new();
    for value in [rect.x, rect.y, rect.w, rect.h] {
        out.extend_from_slice(&value.to_be_bytes());
    }
    out.extend_from_slice(&encoding.to_be_bytes());
    out
}

fn padded(value: &BigUint, len: usize) -> Vec<u8> {
    padded_bytes(&value.to_bytes_be(), len)
}

fn padded_bytes(bytes: &[u8], len: usize) -> Vec<u8> {
    let mut out = vec![0u8; len.saturating_sub(bytes.len())];
    out.extend_from_slice(bytes);
    out
}

#[tokio::test]
async fn input_events_reach_the_server() {
    let (client_io, mut server) = tokio::io::duplex(1 << 16);
    let client = start(config("", ""), client_io);
    fake_none_handshake(&mut server, 8, 8).await;
    client
        .commands
        .send(SessionCommand::Input(vec![
            InputEvent::Key {
                scancode: 0x1E,
                extended: false,
                down: true,
            },
            InputEvent::Pause,
        ]))
        .expect("input");
    let mut received = [0u8; 8 + 16];
    server.read_exact(&mut received).await.expect("messages");
    assert_eq!(
        &received[..8],
        &crate::messages::key_event(u32::from(b'a'), true)
    );
    assert_eq!(&received[8..16], &crate::messages::key_event(0xFF13, true));
    assert_eq!(
        &received[16..24],
        &crate::messages::key_event(0xFF13, false)
    );
}
