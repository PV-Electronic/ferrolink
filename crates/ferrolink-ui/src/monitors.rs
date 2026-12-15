//! Owned by T-028: monitor enumeration.
//!
//! `list` starts a winit event loop that opens no window. The loop reads the monitors in its
//! first `resumed` callback and exits. winit allows only one event loop per process, so a
//! second `list` call in the same process fails with winit's `RecreationAttempt` error.

use anyhow::Context as _;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::monitor::MonitorHandle;
use winit::window::WindowId;

use crate::api::MonitorInfo;

/// Lists the local monitors, in the order the OS reports them. Ids are `0..n` in that order.
pub fn list() -> anyhow::Result<Vec<MonitorInfo>> {
    let event_loop = EventLoop::new().context("could not start the monitor reader")?;
    let mut reader = MonitorReader::default();
    event_loop
        .run_app(&mut reader)
        .context("the monitor reader stopped early")?;
    let monitors = reader
        .monitors
        .context("the monitor reader did not read any monitors")?;
    for monitor in &monitors {
        tracing::debug!(monitor = %describe(monitor), "monitor found");
    }
    Ok(monitors)
}

/// Reads the monitors in the first `resumed` callback and then exits the loop.
#[derive(Default)]
struct MonitorReader {
    monitors: Option<Vec<MonitorInfo>>,
}

impl ApplicationHandler for MonitorReader {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.monitors.is_none() {
            self.monitors = Some(read_monitors(event_loop));
        }
        event_loop.exit();
    }

    fn window_event(&mut self, _event_loop: &ActiveEventLoop, _id: WindowId, _event: WindowEvent) {}
}

fn read_monitors(event_loop: &ActiveEventLoop) -> Vec<MonitorInfo> {
    let primary = event_loop.primary_monitor();
    event_loop
        .available_monitors()
        .enumerate()
        .map(|(index, handle)| {
            let id = u32::try_from(index).unwrap_or(u32::MAX);
            monitor_info(id, &handle, primary.as_ref() == Some(&handle))
        })
        .collect()
}

fn monitor_info(id: u32, handle: &MonitorHandle, primary: bool) -> MonitorInfo {
    let position = handle.position();
    let size = handle.size();
    MonitorInfo {
        id,
        name: handle.name().unwrap_or_else(|| format!("Monitor {id}")),
        x: position.x,
        y: position.y,
        width: size.width,
        height: size.height,
        scale: handle.scale_factor() as f32,
        primary,
    }
}

/// One line per monitor: `id: name, WxH at X,Y, scale S[, primary]`.
fn describe(info: &MonitorInfo) -> String {
    let primary = if info.primary { ", primary" } else { "" };
    format!(
        "{}: {}, {}x{} at {},{}, scale {:.2}{}",
        info.id, info.name, info.width, info.height, info.x, info.y, info.scale, primary
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(id: u32, primary: bool) -> MonitorInfo {
        MonitorInfo {
            id,
            name: "Built-in".to_owned(),
            x: -1920,
            y: 0,
            width: 3024,
            height: 1964,
            scale: 2.0,
            primary,
        }
    }

    #[test]
    fn monitor_info_formatting() {
        assert_eq!(
            describe(&sample(0, true)),
            "0: Built-in, 3024x1964 at -1920,0, scale 2.00, primary"
        );
        assert_eq!(
            describe(&sample(2, false)),
            "2: Built-in, 3024x1964 at -1920,0, scale 2.00"
        );
    }
}
