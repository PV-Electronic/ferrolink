//! Keyboard, Unicode, mouse and wheel as IronRDP fast-path input events (hooks of Contract C8b).

use ironrdp_input::{
    Database, MouseButton as RdpButton, MousePosition, Operation, Scancode, WheelRotations,
};
use ironrdp_pdu::input::fast_path::{FastPathInputEvent, KeyboardFlags};

use crate::api::{InputEvent, MouseButton};

/// Pressed keys and buttons.
///
/// No `Debug`: it holds typed keys. `FastPathInputEvent` carries key codes too: never format it.
/// `Database` tracks what is down, so `release_all` is free and an up for a key that is not down
/// is dropped. A second down for a pressed key becomes release + press, so the window must not
/// forward auto repeat of modifier keys.
#[derive(Default)]
pub(crate) struct InputState(Database);

impl InputState {
    /// Converts a batch of local input to fast-path events.
    pub(crate) fn encode(&mut self, events: Vec<InputEvent>) -> Vec<FastPathInputEvent> {
        let mut out = Vec::new();
        for event in events {
            let ops = match event {
                InputEvent::ReleaseAllKeys => {
                    out.extend(self.release_all());
                    continue;
                }
                InputEvent::Pause => {
                    out.extend(pause());
                    continue;
                }
                other => operations(other),
            };
            out.extend(self.0.apply(ops));
        }
        out
    }

    /// Ctrl down, Alt down, Delete down, then up in reverse order.
    pub(crate) fn ctrl_alt_del(&mut self) -> Vec<FastPathInputEvent> {
        let keys = [(0x1D, false), (0x38, false), (0x53, true)];
        let downs = keys.iter().map(|&k| (k, true));
        let ups = keys.iter().rev().map(|&k| (k, false));
        let events = downs
            .chain(ups)
            .map(|((scancode, extended), down)| InputEvent::Key {
                scancode,
                extended,
                down,
            })
            .collect();
        self.encode(events)
    }

    /// Key-up for everything that is down.
    pub(crate) fn release_all(&mut self) -> Vec<FastPathInputEvent> {
        self.0.release_all().into_vec()
    }
}

/// The `Database` operations for one event (not `ReleaseAllKeys` and not `Pause`).
fn operations(event: InputEvent) -> Vec<Operation> {
    match event {
        InputEvent::Key {
            scancode,
            extended,
            down,
        } => {
            let [low, _] = scancode.to_le_bytes();
            let code = Scancode::from_u8(extended, low);
            vec![if down {
                Operation::KeyPressed(code)
            } else {
                Operation::KeyReleased(code)
            }]
        }
        InputEvent::Unicode { ch, down } => vec![if down {
            Operation::UnicodeKeyPressed(ch)
        } else {
            Operation::UnicodeKeyReleased(ch)
        }],
        InputEvent::MouseMove { x, y } => vec![Operation::MouseMove(MousePosition { x, y })],
        InputEvent::MouseButton { button, down, x, y } => {
            let button = native(button);
            vec![
                Operation::MouseMove(MousePosition { x, y }),
                if down {
                    Operation::MouseButtonPressed(button)
                } else {
                    Operation::MouseButtonReleased(button)
                },
            ]
        }
        InputEvent::Wheel { delta_x, delta_y } => [(true, delta_y), (false, delta_x)]
            .into_iter()
            .filter(|&(_, units)| units != 0)
            .map(|(is_vertical, rotation_units)| {
                Operation::WheelRotations(WheelRotations {
                    is_vertical,
                    rotation_units,
                })
            })
            .collect(),
        InputEvent::ReleaseAllKeys | InputEvent::Pause => Vec::new(),
    }
}

/// Ctrl with the E1 prefix down, NumLock down, then both up (what a real Pause key sends).
fn pause() -> [FastPathInputEvent; 4] {
    let ctrl = KeyboardFlags::EXTENDED1;
    let none = KeyboardFlags::empty();
    let up = KeyboardFlags::RELEASE;
    [
        FastPathInputEvent::KeyboardEvent(ctrl, 0x1D),
        FastPathInputEvent::KeyboardEvent(none, 0x45),
        FastPathInputEvent::KeyboardEvent(ctrl | up, 0x1D),
        FastPathInputEvent::KeyboardEvent(up, 0x45),
    ]
}

fn native(button: MouseButton) -> RdpButton {
    match button {
        MouseButton::Left => RdpButton::Left,
        MouseButton::Right => RdpButton::Right,
        MouseButton::Middle => RdpButton::Middle,
        MouseButton::X1 => RdpButton::X1,
        MouseButton::X2 => RdpButton::X2,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(flags: KeyboardFlags, code: u8) -> FastPathInputEvent {
        FastPathInputEvent::KeyboardEvent(flags, code)
    }

    fn down(scancode: u16) -> InputEvent {
        InputEvent::Key {
            scancode,
            extended: false,
            down: true,
        }
    }

    #[test]
    fn ctrl_alt_del_sequence_order() {
        let none = KeyboardFlags::empty();
        let ext = KeyboardFlags::EXTENDED;
        let up = KeyboardFlags::RELEASE;
        let mut state = InputState::default();
        assert_eq!(
            state.ctrl_alt_del(),
            vec![
                key(none, 0x1D),
                key(none, 0x38),
                key(ext, 0x53),
                key(ext | up, 0x53),
                key(up, 0x38),
                key(up, 0x1D),
            ]
        );
        assert!(state.release_all().is_empty());
    }

    #[test]
    fn release_all_sends_ups_for_pressed() {
        let mut state = InputState::default();
        assert_eq!(state.encode(vec![down(0x1E), down(0x30)]).len(), 2);
        let ups = state.release_all();
        assert_eq!(ups.len(), 2);
        assert!(ups.contains(&key(KeyboardFlags::RELEASE, 0x1E)));
        assert!(ups.contains(&key(KeyboardFlags::RELEASE, 0x30)));
        assert!(state.release_all().is_empty());
        // The same through a batch.
        state.encode(vec![down(0x1E)]);
        assert_eq!(state.encode(vec![InputEvent::ReleaseAllKeys]).len(), 1);
    }

    #[test]
    fn pause_sends_e1_ctrl_and_numlock() {
        let none = KeyboardFlags::empty();
        let e1 = KeyboardFlags::EXTENDED1;
        let up = KeyboardFlags::RELEASE;
        assert_eq!(
            InputState::default().encode(vec![InputEvent::Pause]),
            vec![
                key(e1, 0x1D),
                key(none, 0x45),
                key(e1 | up, 0x1D),
                key(up, 0x45),
            ]
        );
    }

    #[test]
    fn auto_repeat_is_sent_as_release_and_press() {
        let mut state = InputState::default();
        assert_eq!(state.encode(vec![down(0x1E)]).len(), 1);
        assert_eq!(
            state.encode(vec![down(0x1E)]),
            vec![
                key(KeyboardFlags::RELEASE, 0x1E),
                key(KeyboardFlags::empty(), 0x1E)
            ]
        );
    }

    #[test]
    fn wheel_skips_zero_axes() {
        let mut state = InputState::default();
        let events = state.encode(vec![InputEvent::Wheel {
            delta_x: 0,
            delta_y: 120,
        }]);
        assert_eq!(events.len(), 1);
    }
}
