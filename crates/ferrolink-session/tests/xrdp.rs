//! Lab test against an xrdp server (Standard RDP Security is not used; xrdp speaks TLS only).
//!
//! Ignored by default. It runs only when the four environment variables below are set, and
//! the credentials are read from the environment only (never committed):
//!
//! - `FERROLINK_XRDP_HOST`, `FERROLINK_XRDP_PORT`
//! - `FERROLINK_XRDP_USER`, `FERROLINK_XRDP_PASSWORD`
//!
//! Start the container as described in `docs/testing/lab.md`, then:
//! `cargo test --locked -p ferrolink-session --test xrdp -- --ignored`

use std::sync::Arc;
use std::time::Duration;

use ferrolink_core::model::ResolvedSettings;
use ferrolink_secrets::Credentials;
use ferrolink_session::{
    spawn_session, DisconnectReason, InputEvent, SessionCommand, SessionConfig, SessionEvent,
    SessionHandle,
};
use ferrolink_transport::TrustDecision;
use secrecy::SecretString;

/// Time allowed for connect plus the first frame.
const CONNECT_WAIT: Duration = Duration::from_secs(60);
/// Time allowed for the resize to be applied and for the disconnect to finish.
const STEP_WAIT: Duration = Duration::from_secs(20);

/// The four lab variables, or `None` (the test then skips) when one is missing.
struct LabVars {
    host: String,
    port: String,
    user: String,
    password: String,
}

fn lab_vars() -> Option<LabVars> {
    let get = |name: &str| std::env::var(name).ok();
    Some(LabVars {
        host: get("FERROLINK_XRDP_HOST")?,
        port: get("FERROLINK_XRDP_PORT")?,
        user: get("FERROLINK_XRDP_USER")?,
        password: get("FERROLINK_XRDP_PASSWORD")?,
    })
}

fn lab_config(vars: LabVars) -> SessionConfig {
    let port: u16 = vars
        .port
        .parse()
        .expect("FERROLINK_XRDP_PORT is not a port number");
    SessionConfig {
        host: vars.host,
        port,
        settings: ResolvedSettings::microsoft_rdp_direct(),
        credentials: Credentials::from_input(&vars.user, None, SecretString::from(vars.password)),
        cert_pin: None,
        client_name: "ferrolink-test".to_owned(),
        initial_size: (1280, 720),
        scale_percent: 100,
        keyboard_layout: 0x0409,
        wake_ui: Arc::new(|| {}),
        // xrdp has no NLA: it speaks TLS only.
        require_nla: false,
        legacy_security: false,
        older_tls: false,
        protocol: ferrolink_core::model::Protocol::Rdp,
    }
}

/// The next event, or a panic when none arrives within `wait`.
async fn next_event(handle: &SessionHandle, wait: Duration) -> SessionEvent {
    let deadline = tokio::time::Instant::now() + wait;
    loop {
        if let Ok(event) = handle.events.try_recv() {
            return event;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "no event within {wait:?}"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// Waits for `Connected` and then for the first `FrameUpdated`, answering the certificate
/// question once with `TrustOnce`.
async fn connect_and_first_frame(handle: &SessionHandle) {
    let deadline = tokio::time::Instant::now() + CONNECT_WAIT;
    let mut connected = false;
    // Labels of the events seen so far (stage names and variant names only, never payloads),
    // printed when the wait runs out so a CI failure shows how far the session got.
    let mut seen: Vec<String> = Vec::new();
    loop {
        let event = loop {
            if let Ok(event) = handle.events.try_recv() {
                break event;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "no first frame within {CONNECT_WAIT:?}; events seen: {seen:?}"
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        };
        seen.push(match &event {
            SessionEvent::Stage(name) => format!("stage:{name}"),
            SessionEvent::TrustRequired { .. } => "trust-required".to_owned(),
            SessionEvent::Connected { .. } => "connected".to_owned(),
            SessionEvent::FrameUpdated { .. } => "frame".to_owned(),
            _ => "other".to_owned(),
        });
        match event {
            SessionEvent::TrustRequired { .. } => handle
                .commands
                .send(SessionCommand::CertDecision(TrustDecision::TrustOnce))
                .expect("session task is gone"),
            SessionEvent::Connected { width, height, .. } => {
                assert!(width > 0 && height > 0, "empty desktop size");
                connected = true;
            }
            SessionEvent::FrameUpdated { dirty } => {
                assert!(connected, "frame before Connected");
                assert!(!dirty.is_empty(), "frame without dirty rectangles");
                return;
            }
            SessionEvent::Disconnected(reason) => panic!("disconnected early: {reason:?}"),
            _ => {}
        }
    }
}

/// Waits for `Disconnected` and returns its reason.
async fn expect_disconnect(handle: &SessionHandle) -> DisconnectReason {
    loop {
        if let SessionEvent::Disconnected(reason) = next_event(handle, STEP_WAIT).await {
            return reason;
        }
    }
}

/// Connects to the lab xrdp, types a key, resizes to 1024x576 and disconnects.
#[tokio::test]
#[ignore = "needs lab server"]
async fn connect_xrdp_session_flow() {
    let Some(vars) = lab_vars() else {
        eprintln!("skipped: FERROLINK_XRDP_HOST, _PORT, _USER and _PASSWORD must be set");
        return;
    };
    let handle = spawn_session(lab_config(vars), &tokio::runtime::Handle::current());

    connect_and_first_frame(&handle).await;

    // Scancode 0x1E is "a" on a US layout: press, then release.
    handle
        .commands
        .send(SessionCommand::Input(vec![
            InputEvent::Key {
                scancode: 0x1E,
                extended: false,
                down: true,
            },
            InputEvent::Key {
                scancode: 0x1E,
                extended: false,
                down: false,
            },
        ]))
        .expect("session task is gone");

    handle
        .commands
        .send(SessionCommand::Resize {
            width: 1024,
            height: 576,
            scale_percent: 100,
        })
        .expect("session task is gone");

    let deadline = tokio::time::Instant::now() + STEP_WAIT;
    let mut resized = false;
    while !resized {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        match next_event(&handle, remaining.max(Duration::from_millis(1))).await {
            SessionEvent::Resized { width, height } => {
                assert_eq!((width, height), (1024, 576), "resize was not applied");
                resized = true;
            }
            SessionEvent::Disconnected(reason) => panic!("disconnected during resize: {reason:?}"),
            _ => {}
        }
    }

    handle
        .commands
        .send(SessionCommand::Disconnect)
        .expect("session task is gone");
    assert_eq!(expect_disconnect(&handle).await, DisconnectReason::User);
}
