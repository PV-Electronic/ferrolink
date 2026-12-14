//! Owned by T-018: window sizing, scaling and coordinate math (Contract C4).
//!
//! Units: `initial_client_size` works in LOGICAL px. `remote_size` converts logical → physical.
//! `fit_rect` and `client_to_remote` take the client size and points in PHYSICAL px
//! (winit's `inner_size()` and `CursorMoved` positions are physical).

/// Window size presets in logical px, largest first.
pub const PRESETS: [(u16, u16); 5] = [
    (1920, 1080),
    (1600, 900),
    (1366, 768),
    (1280, 720),
    (1024, 576),
];
/// Title bar height in logical px.
pub const TITLE_BAR: u32 = 32;
/// Margin kept free around the window in logical px.
pub const MARGIN: u32 = 32;

/// Usable area of a monitor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorkArea {
    /// Width in logical px.
    pub width: u32,
    /// Height in logical px.
    pub height: u32,
    /// OS scale factor.
    pub scale: f32,
}

/// Initial client size in logical px.
pub fn initial_client_size(_area: WorkArea) -> (u16, u16) {
    todo!()
}

/// Remote size in physical px, width even, clamped to 200..=8192.
pub fn remote_size(_client_logical: (u32, u32), _scale: f32) -> (u16, u16) {
    todo!()
}

/// Nearest of 100, 125, 150, 175, 200.
pub fn default_remote_scale(_local_scale: f32) -> u16 {
    todo!()
}

/// Next scale step of 25, clamped to 100..=200.
pub fn next_scale(_current: u16, _up: bool) -> u16 {
    todo!()
}

/// Smart sizing: rectangle (x, y, w, h) in client px where the remote image is drawn, aspect
/// kept, centred.
pub fn fit_rect(_remote: (u16, u16), _client: (u32, u32)) -> (f32, f32, f32, f32) {
    todo!()
}

/// Maps a client-px point back to remote px (for mouse input). `None` if outside the image.
pub fn client_to_remote(
    _p: (f32, f32),
    _remote: (u16, u16),
    _client: (u32, u32),
    _smart: bool,
) -> Option<(u16, u16)> {
    todo!()
}
