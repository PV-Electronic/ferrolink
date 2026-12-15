//! Owned by T-018: window sizing, scaling and coordinate math (Contract C4).
//!
//! Units: `initial_client_size` works in LOGICAL px. `remote_size` converts logical → physical.
//! `fit_rect` and `client_to_remote` take the client size and points in PHYSICAL px
//! (winit's `inner_size()` and `CursorMoved` positions are physical).
//!
//! All functions are pure: no I/O, no global state.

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

/// Allowed remote scale percentages (default choices, nearest wins).
const SCALES: [u16; 5] = [100, 125, 150, 175, 200];
/// Smallest remote dimension in physical px.
const MIN_REMOTE: u32 = 200;
/// Largest remote dimension in physical px.
const MAX_REMOTE: u32 = 8192;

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

/// Initial client size in logical px: the largest preset that fits the work area with the
/// title bar and margin, or the smallest preset when none fits.
pub fn initial_client_size(area: WorkArea) -> (u16, u16) {
    PRESETS
        .iter()
        .copied()
        .find(|&(w, h)| {
            u32::from(w) + MARGIN <= area.width && u32::from(h) + TITLE_BAR + MARGIN <= area.height
        })
        .unwrap_or(PRESETS[PRESETS.len() - 1])
}

/// Remote size in physical px, width even, clamped to 200..=8192.
pub fn remote_size(client_logical: (u32, u32), scale: f32) -> (u16, u16) {
    let w = scaled(client_logical.0, scale).clamp(MIN_REMOTE, MAX_REMOTE) & !1;
    let h = scaled(client_logical.1, scale).clamp(MIN_REMOTE, MAX_REMOTE);
    (w as u16, h as u16)
}

/// Multiplies a logical dimension by the scale and rounds down to whole physical px.
fn scaled(value: u32, scale: f32) -> u32 {
    (value as f32 * scale).floor() as u32
}

/// Nearest of 100, 125, 150, 175, 200 to `local_scale * 100`. Ties go up.
pub fn default_remote_scale(local_scale: f32) -> u16 {
    let pct = local_scale * 100.0;
    if pct.is_nan() {
        return SCALES[0];
    }
    let pct = pct.clamp(0.0, 1000.0);
    let mut best = SCALES[0];
    let mut best_dist = f32::INFINITY;
    for &candidate in &SCALES {
        let dist = (f32::from(candidate) - pct).abs();
        if dist <= best_dist {
            best = candidate;
            best_dist = dist;
        }
    }
    best
}

/// Next scale step of 25, clamped to 100..=200.
pub fn next_scale(current: u16, up: bool) -> u16 {
    let step: i32 = if up { 25 } else { -25 };
    (i32::from(current) + step).clamp(100, 200) as u16
}

/// Smart sizing: rectangle (x, y, w, h) in client px where the remote image is drawn, aspect
/// kept, centred.
pub fn fit_rect(remote: (u16, u16), client: (u32, u32)) -> (f32, f32, f32, f32) {
    let rw = f32::from(remote.0.max(1));
    let rh = f32::from(remote.1.max(1));
    let cw = client.0 as f32;
    let ch = client.1 as f32;
    let s = (cw / rw).min(ch / rh);
    let (w, h) = (rw * s, rh * s);
    ((cw - w) / 2.0, (ch - h) / 2.0, w, h)
}

/// Maps a client-px point back to remote px (for mouse input). `None` if outside the image.
///
/// With `smart` false the remote image is drawn 1:1 at the top-left corner. With `smart` true
/// the image is drawn at the rectangle given by [`fit_rect`]. The result is clamped to
/// `rw - 1` and `rh - 1`.
pub fn client_to_remote(
    p: (f32, f32),
    remote: (u16, u16),
    client: (u32, u32),
    smart: bool,
) -> Option<(u16, u16)> {
    let rw = f32::from(remote.0.max(1));
    let rh = f32::from(remote.1.max(1));
    let (ox, oy, sx, sy) = if smart {
        let (x, y, w, h) = fit_rect(remote, client);
        (x, y, w / rw, h / rh)
    } else {
        (0.0, 0.0, 1.0, 1.0)
    };
    let rx = (p.0 - ox) / sx;
    let ry = (p.1 - oy) / sy;
    if !(0.0..rw).contains(&rx) || !(0.0..rh).contains(&ry) {
        return None;
    }
    Some((
        (rx.floor() as u16).min(remote.0.saturating_sub(1)),
        (ry.floor() as u16).min(remote.1.saturating_sub(1)),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn area(width: u32, height: u32) -> WorkArea {
        WorkArea {
            width,
            height,
            scale: 1.0,
        }
    }

    #[test]
    fn notebook_1536x816_gets_1280x720() {
        assert_eq!(initial_client_size(area(1536, 816)), (1280, 720));
    }

    #[test]
    fn notebook_1280x672_gets_1024x576() {
        assert_eq!(initial_client_size(area(1280, 672)), (1024, 576));
    }

    #[test]
    fn desktop_2560x1400_gets_1920x1080() {
        assert_eq!(initial_client_size(area(2560, 1400)), (1920, 1080));
    }

    #[test]
    fn tiny_area_falls_back() {
        assert_eq!(initial_client_size(area(100, 100)), (1024, 576));
    }

    #[test]
    fn remote_size_even_width() {
        assert_eq!(remote_size((1001, 600), 1.0), (1000, 600));
        assert_eq!(remote_size((1001, 601), 1.0), (1000, 601));
    }

    #[test]
    fn remote_size_clamped() {
        assert_eq!(remote_size((10, 10), 1.0), (200, 200));
        assert_eq!(remote_size((10000, 10000), 1.0), (8192, 8192));
    }

    #[test]
    fn default_scale_rounding() {
        assert_eq!(default_remote_scale(1.0), 100);
        assert_eq!(default_remote_scale(1.25), 125);
        assert_eq!(default_remote_scale(1.3), 125);
        assert_eq!(default_remote_scale(1.4), 150);
        assert_eq!(default_remote_scale(2.5), 200);
    }

    #[test]
    fn next_scale_clamps() {
        assert_eq!(next_scale(100, false), 100);
        assert_eq!(next_scale(200, true), 200);
        assert_eq!(next_scale(125, true), 150);
        assert_eq!(next_scale(150, false), 125);
    }

    #[test]
    fn fit_rect_letterbox() {
        let (x, y, w, h) = fit_rect((1920, 1080), (1000, 1000));
        assert!((x - 0.0).abs() < 1e-3);
        assert!((y - 218.75).abs() < 1e-3);
        assert!((w - 1000.0).abs() < 1e-3);
        assert!((h - 562.5).abs() < 1e-3);
    }

    #[test]
    fn client_to_remote_outside_none() {
        // Fixed mode: remote 1280x720 drawn at the top-left of a 1600x900 client.
        assert_eq!(
            client_to_remote((1280.0, 0.0), (1280, 720), (1600, 900), false),
            None
        );
        assert_eq!(
            client_to_remote((-1.0, 5.0), (1280, 720), (1600, 900), false),
            None
        );
        assert_eq!(
            client_to_remote((10.0, 10.0), (1280, 720), (1600, 900), false),
            Some((10, 10))
        );
        // Smart: 1920x1080 in a 1000x1000 client is drawn at y 218.75..781.25.
        assert_eq!(
            client_to_remote((500.0, 100.0), (1920, 1080), (1000, 1000), true),
            None
        );
        assert_eq!(
            client_to_remote((500.0, 500.0), (1920, 1080), (1000, 1000), true),
            Some((960, 540))
        );
    }

    proptest! {
        #[test]
        fn client_to_remote_smart_inverse(
            rw in 200u16..=4096,
            rh in 200u16..=4096,
            cw in 1u32..=5000,
            ch in 1u32..=5000,
            fx in 0.0f32..1.0,
            fy in 0.0f32..1.0,
        ) {
            let px = ((fx * f32::from(rw)).floor() as u16).min(rw - 1);
            let py = ((fy * f32::from(rh)).floor() as u16).min(rh - 1);
            let (x, y, w, h) = fit_rect((rw, rh), (cw, ch));
            let sx = w / f32::from(rw);
            let sy = h / f32::from(rh);
            // Centre of the remote pixel, in client px.
            let p = (x + (f32::from(px) + 0.5) * sx, y + (f32::from(py) + 0.5) * sy);
            let back = client_to_remote(p, (rw, rh), (cw, ch), true);
            prop_assert!(back.is_some());
            let (bx, by) = back.unwrap_or((0, 0));
            prop_assert!(i32::from(bx).abs_diff(i32::from(px)) <= 1);
            prop_assert!(i32::from(by).abs_diff(i32::from(py)) <= 1);
        }
    }
}
