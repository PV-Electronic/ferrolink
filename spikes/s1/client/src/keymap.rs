//! Question 7: winit `KeyCode` -> set-1 scancode. Spike subset; T-019 owns the full table.

use winit::keyboard::{KeyCode, PhysicalKey};
use winit::platform::scancode::PhysicalKeyExtScancode as _;

/// The platform's own code: Windows set-1 (0xE0xx = extended), X11/Wayland evdev, macOS virtual
/// key. Only the Windows value is an RDP scancode. Never log it.
pub fn native_scancode(key: PhysicalKey) -> Option<u32> {
    key.to_scancode()
}

/// `(scancode, extended)`.
pub fn scancode(code: KeyCode) -> Option<(u16, bool)> {
    use KeyCode as K;
    let plain = |c| Some((c, false));
    let extended = |c| Some((c, true));
    match code {
        K::Escape => plain(0x01),
        K::Digit1 => plain(0x02),
        K::Digit2 => plain(0x03),
        K::KeyA => plain(0x1E),
        K::KeyB => plain(0x30),
        K::KeyQ => plain(0x10),
        K::Tab => plain(0x0F),
        K::Enter => plain(0x1C),
        K::Space => plain(0x39),
        K::Backspace => plain(0x0E),
        K::ShiftLeft => plain(0x2A),
        K::ControlLeft => plain(0x1D),
        K::ControlRight => extended(0x1D),
        K::AltLeft => plain(0x38),
        K::AltRight => extended(0x38),
        K::SuperLeft => extended(0x5B),
        K::ArrowUp => extended(0x48),
        K::ArrowDown => extended(0x50),
        K::ArrowLeft => extended(0x4B),
        K::ArrowRight => extended(0x4D),
        K::Delete => extended(0x53),
        K::IntlBackslash => plain(0x56),
        _ => None,
    }
}

/// Keys whose auto repeat must not reach the server (see `input::InputState`).
pub fn is_modifier(code: KeyCode) -> bool {
    use KeyCode as K;
    matches!(
        code,
        K::ShiftLeft
            | K::ShiftRight
            | K::ControlLeft
            | K::ControlRight
            | K::AltLeft
            | K::AltRight
            | K::SuperLeft
            | K::SuperRight
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_scancode_of_a_letter_exists() {
        assert!(native_scancode(PhysicalKey::Code(KeyCode::KeyA)).is_some());
    }
}
