//! Headless scripted client. Environment:
//! S1_HOST, S1_PORT (3389), S1_USER, S1_PASSWORD, S1_DOMAIN, S1_REQUIRE_NLA (1),
//! S1_BPP (32), S1_SCALE (100), S1_SIZE (1280x720), S1_PIN, S1_TRUST (accept|reject),
//! S1_TRUST_WAIT_SECS (0), S1_RESIZE (WxH@SCALE, comma separated), S1_SECONDS (20),
//! S1_TYPE (text to type as scancodes), S1_CLIP (local clipboard text), S1_OUT (screenshot.ppm).

use std::sync::Arc;
use std::time::Duration;

use anyhow::Context as _;
use parking_lot::Mutex;
use s1_client::connect::{connect, Settings};
use s1_client::input::{Button, InputEvent};
use s1_client::logging;
use s1_client::session::{self, Command, Emitter, Event, Framebuffer};
use tokio::sync::mpsc;
use tokio::time::Instant;

fn var(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

fn size(text: &str) -> Option<(u16, u16)> {
    let (w, h) = text.split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?))
}

fn settings() -> anyhow::Result<Settings> {
    let (width, height) =
        size(&var("S1_SIZE").unwrap_or_else(|| "1280x720".into())).context("S1_SIZE")?;
    Ok(Settings {
        host: var("S1_HOST").context("S1_HOST")?,
        port: var("S1_PORT").map_or(Ok(3389), |p| p.parse())?,
        username: var("S1_USER").context("S1_USER")?,
        password: var("S1_PASSWORD").context("S1_PASSWORD")?,
        domain: var("S1_DOMAIN"),
        width,
        height,
        scale_percent: var("S1_SCALE").map_or(Ok(100), |p| p.parse())?,
        color_depth: var("S1_BPP").map_or(Ok(32), |p| p.parse())?,
        keyboard_layout: 0x0409,
        admin_session: var("S1_ADMIN").is_some(),
        require_nla: var("S1_REQUIRE_NLA").as_deref() != Some("0"),
        cert_pin: var("S1_PIN"),
    })
}

/// US scancodes for the characters the probe types.
fn scancode(c: char) -> Option<u16> {
    const ROWS: [(&str, u16); 4] = [
        ("1234567890", 0x02),
        ("qwertyuiop", 0x10),
        ("asdfghjkl", 0x1E),
        ("zxcvbnm", 0x2C),
    ];
    if c == ' ' {
        return Some(0x39);
    }
    ROWS.iter().find_map(|(keys, first)| {
        let at = keys.find(c)?;
        Some(first + u16::try_from(at).ok()?)
    })
}

fn typing(text: &str) -> Vec<InputEvent> {
    text.chars()
        .filter_map(scancode)
        .flat_map(|scancode| {
            [true, false].map(|down| InputEvent::Key {
                scancode,
                extended: false,
                down,
            })
        })
        .collect()
}

fn pointer_script() -> Vec<InputEvent> {
    let click = |down| InputEvent::MouseButton {
        button: Button::Left,
        down,
        x: 700,
        y: 500,
    };
    vec![
        InputEvent::MouseMove { x: 700, y: 500 },
        click(true),
        click(false),
        InputEvent::Wheel {
            delta_x: 0,
            delta_y: -120,
        },
        InputEvent::Unicode {
            ch: '\u{e4}',
            down: true,
        },
        InputEvent::Unicode {
            ch: '\u{e4}',
            down: false,
        },
    ]
}

fn save_ppm(path: &str, fb: &Framebuffer) -> std::io::Result<()> {
    let mut data = format!("P6\n{} {}\n255\n", fb.width, fb.height).into_bytes();
    fb.pixels
        .as_chunks::<4>()
        .0
        .iter()
        .for_each(|p| data.extend_from_slice(&p[..3]));
    std::fs::write(path, data)
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    logging::init();
    let s = settings()?;
    let (backend, clip_events) = session::clipboard_pair(&s);
    let wait: u64 = var("S1_TRUST_WAIT_SECS").map_or(Ok(0), |v| v.parse())?;
    let accept = var("S1_TRUST").as_deref() != Some("reject");
    let started = Instant::now();
    let (result, framed) = connect(&s, backend, |hash| async move {
        println!("untrusted certificate {hash}; waiting {wait} s before CredSSP");
        tokio::time::sleep(Duration::from_secs(wait)).await;
        accept
    })
    .await?;
    println!(
        "connected after {:?}, desktop {}x{}",
        started.elapsed(),
        result.desktop_size.width,
        result.desktop_size.height
    );
    run_script(result, framed, clip_events).await
}

async fn run_script(
    result: ironrdp_connector::ConnectionResult,
    framed: s1_client::connect::Framed,
    clip_events: mpsc::UnboundedReceiver<s1_client::clipboard::ClipEvent>,
) -> anyhow::Result<()> {
    let fb = Arc::new(Mutex::new(Framebuffer::new(0, 0)));
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let (ev_tx, mut ev_rx) = mpsc::unbounded_channel();
    let out = Emitter {
        events: ev_tx,
        wake: Arc::new(|| {}),
    };
    let task = tokio::spawn(session::run(
        result,
        framed,
        Arc::clone(&fb),
        cmd_rx,
        clip_events,
        out,
    ));
    let seconds: u64 = var("S1_SECONDS").map_or(Ok(20), |v| v.parse())?;
    let end = tokio::time::sleep(Duration::from_secs(seconds));
    tokio::pin!(end);
    let mut resizes: Vec<String> = var("S1_RESIZE")
        .map(|v| v.split(',').map(str::to_owned).collect())
        .unwrap_or_default();
    let mut step = tokio::time::interval_at(
        Instant::now() + Duration::from_secs(6),
        Duration::from_secs(4),
    );
    let (mut frames, mut pixels, mut steps) = (0_u64, 0_u64, 0_u32);
    loop {
        tokio::select! {
            event = ev_rx.recv() => match event {
                Some(Event::FrameUpdated(rects)) => {
                    frames += 1;
                    pixels += rects.iter().map(|r| u64::from(r.w) * u64::from(r.h)).sum::<u64>();
                }
                Some(Event::PointerShape { width, height, .. }) => println!("pointer {width}x{height}"),
                Some(Event::Disconnected(reason)) => {
                    println!("disconnected: {reason}");
                    break;
                }
                Some(Event::RemoteClipboardText(text)) => {
                    println!("event RemoteClipboardText ({} bytes)", text.len());
                }
                Some(Event::Resized(width, height)) => println!("event Resized({width}, {height})"),
                // `Event`'s `Debug` prints the variant name only.
                Some(other) => println!("event {other:?}"),
                None => break,
            },
            _ = step.tick() => {
                steps += 1;
                if steps == 1 {
                    if let Some(text) = var("S1_CLIP") {
                        cmd_tx.send(Command::ClipboardLocalText(text))?;
                    }
                    cmd_tx.send(Command::Input(pointer_script()))?;
                    if let Some(text) = var("S1_TYPE") {
                        cmd_tx.send(Command::Input(typing(&text)))?;
                    }
                } else if !resizes.is_empty() {
                    let spec = resizes.remove(0);
                    let (dim, scale) = spec.split_once('@').unwrap_or((&spec, "100"));
                    let (width, height) = size(dim).context("S1_RESIZE")?;
                    println!("request resize {width}x{height} at {scale}%");
                    cmd_tx.send(Command::Resize { width, height, scale_percent: scale.parse()? })?;
                }
            }
            _ = &mut end => {
                if let Some(path) = var("S1_OUT") {
                    save_ppm(&path, &fb.lock())?;
                    println!("screenshot {path}");
                }
                cmd_tx.send(Command::Disconnect)?;
                end.as_mut().reset(Instant::now() + Duration::from_secs(60));
            }
        }
    }
    println!("frames {frames}, updated pixels {pixels}");
    task.await?;
    Ok(())
}
