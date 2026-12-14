//! Test app for question 11: logs every file macOS asks it to open, plus argv, to
//! $TMPDIR/s1-openfiles.log. Exits after 8 seconds.

#[cfg(target_os = "macos")]
#[path = "../platform/macos.rs"]
mod macos;

#[cfg(target_os = "macos")]
fn main() -> Result<(), winit::error::EventLoopError> {
    use std::io::Write as _;
    use std::time::{Duration, Instant};
    use winit::application::ApplicationHandler;
    use winit::event::WindowEvent;
    use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
    use winit::window::WindowId;

    fn log(line: &str) {
        let path = std::env::temp_dir().join("s1-openfiles.log");
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path);
        if let Ok(mut file) = file {
            let _ = writeln!(file, "{line}");
        }
    }

    struct App {
        start: Instant,
    }
    impl ApplicationHandler<()> for App {
        fn resumed(&mut self, _: &ActiveEventLoop) {
            log(&format!(
                "resumed after {:?}, files {:?}",
                self.start.elapsed(),
                macos::take_opened_files()
            ));
        }
        fn user_event(&mut self, _: &ActiveEventLoop, _: ()) {
            log(&format!(
                "opened after {:?}: {:?}",
                self.start.elapsed(),
                macos::take_opened_files()
            ));
        }
        fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
        fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
            let end = self.start + Duration::from_secs(8);
            if Instant::now() >= end {
                event_loop.exit();
            }
            event_loop.set_control_flow(ControlFlow::WaitUntil(end));
        }
    }

    log(&format!(
        "pid {} argv {:?}",
        std::process::id(),
        std::env::args().collect::<Vec<_>>()
    ));
    let event_loop = EventLoop::<()>::with_user_event().build()?;
    let proxy = event_loop.create_proxy();
    macos::install_open_handler(move || {
        let _ = proxy.send_event(());
    });
    event_loop.run_app(&mut App {
        start: Instant::now(),
    })
}

#[cfg(not(target_os = "macos"))]
fn main() {}
