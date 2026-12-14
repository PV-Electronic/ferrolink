//! Log setup of the binaries. `egui-winit` 0.38 logs every key with its character at `trace`
//! (`src/lib.rs:1128`), and winit on macOS can log whole events at `debug`, so both are capped at
//! `warn` whatever the user asks for.

use tracing::{Level, Metadata, Subscriber};
use tracing_subscriber::filter::{filter_fn, Directive};
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::util::SubscriberInitExt as _;
use tracing_subscriber::EnvFilter;

/// Crates whose own log messages can contain typed keys.
const KEY_LOGGERS: [&str; 2] = ["winit", "egui_winit"];

/// The user's filter with the two caps appended, so they replace `winit=` / `egui_winit=`.
fn env_filter(user: &str) -> EnvFilter {
    KEY_LOGGERS
        .iter()
        .fold(EnvFilter::new(user), |filter, name| {
            // infallible: constant crate name and level
            #[allow(clippy::expect_used)]
            let cap: Directive = format!("{name}=warn").parse().expect("valid directive");
            filter.add_directive(cap)
        })
}

/// Second line of defence: a more specific directive (`winit::platform_impl=trace`) or a span
/// directive (`[span]=trace`) wins over the appended caps, but not over this.
fn allowed(meta: &Metadata<'_>) -> bool {
    let target = meta.target();
    let logs_keys = KEY_LOGGERS.iter().any(|name| {
        target
            .strip_prefix(name)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with("::"))
    });
    !logs_keys || *meta.level() <= Level::WARN
}

/// The subscriber for `user` (the text of `RUST_LOG` or `--log-level`).
pub fn subscriber<W>(user: &str, writer: W) -> impl Subscriber + Send + Sync
where
    W: for<'a> MakeWriter<'a> + Send + Sync + 'static,
{
    tracing_subscriber::registry()
        .with(env_filter(user))
        .with(filter_fn(allowed))
        .with(tracing_subscriber::fmt::layer().with_writer(writer))
}

/// Installs the subscriber, including the bridge for `log` records.
pub fn init() {
    let user = std::env::var("RUST_LOG").unwrap_or_default();
    subscriber(&user, std::io::stdout).init();
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::sync::{Arc, Mutex};

    use super::*;

    #[derive(Clone, Default)]
    struct Buffer(Arc<Mutex<Vec<u8>>>);

    impl io::Write for Buffer {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn capture(user: &str) -> String {
        let buffer = Buffer::default();
        let writer = buffer.clone();
        let subscriber = subscriber(user, move || writer.clone());
        tracing::subscriber::with_default(subscriber, || {
            let span = tracing::error_span!("key_span");
            let _entered = span.enter();
            // egui-winit uses `log`, winit uses `tracing`.
            log::trace!(target: "egui_winit", "secret egui trace");
            log::debug!(target: "egui_winit::clipboard", "secret egui debug");
            tracing::trace!(target: "winit", "secret winit trace");
            tracing::debug!(target: "winit::platform_impl::macos::app_state", "secret winit debug");
            log::trace!(target: "other_crate", "bridge works");
            log::warn!(target: "egui_winit", "egui warning kept");
        });
        let bytes = buffer.0.lock().unwrap().clone();
        String::from_utf8(bytes).unwrap()
    }

    #[test]
    fn user_filter_cannot_enable_key_logging() {
        // Ignore "already set": only this crate's tests install it.
        let _ = tracing_log::LogTracer::init();
        for user in [
            "trace",
            "trace,egui_winit=trace,winit=trace",
            "trace,egui_winit::clipboard=trace,winit::platform_impl=trace",
            "trace,[key_span]=trace",
        ] {
            let out = capture(user);
            assert!(!out.contains("secret"), "{user}: {out}");
            assert!(out.contains("bridge works"), "{user}: {out}");
            assert!(out.contains("egui warning kept"), "{user}: {out}");
        }
    }
}
