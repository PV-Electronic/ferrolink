//! Question 3: keyboard (scancode and Unicode), mouse and wheel as fast-path input events.

use std::fmt;

use ironrdp_input::{Database, MouseButton, MousePosition, Operation, Scancode, WheelRotations};
use ironrdp_pdu::input::fast_path::{FastPathInputEvent, KeyboardFlags};

/// Contract C8 `InputEvent`.
#[derive(Clone, PartialEq)]
pub enum InputEvent {
    Key {
        scancode: u16,
        extended: bool,
        down: bool,
    },
    Unicode {
        ch: char,
        down: bool,
    },
    MouseMove {
        x: u16,
        y: u16,
    },
    MouseButton {
        button: Button,
        down: bool,
        x: u16,
        y: u16,
    },
    Wheel {
        delta_x: i16,
        delta_y: i16,
    },
    ReleaseAllKeys,
    /// Proposed C8 addition: Pause/Break needs the E1 prefix, which `Key` cannot express.
    Pause,
}

/// Variant name only: the payload is typed or clipboard data and must never be logged.
impl fmt::Debug for InputEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Key { .. } => "Key",
            Self::Unicode { .. } => "Unicode",
            Self::MouseMove { .. } => "MouseMove",
            Self::MouseButton { .. } => "MouseButton",
            Self::Wheel { .. } => "Wheel",
            Self::ReleaseAllKeys => "ReleaseAllKeys",
            Self::Pause => "Pause",
        })
    }
}

/// Contract C8 `MouseButton`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
    X1,
    X2,
}

/// C8b `InputState`: `ironrdp_input::Database` tracks pressed keys and buttons, so `release_all`
/// is free and an up for a key that is not down is dropped. A second down for a pressed KEY is
/// not dropped: it becomes release + press. The window therefore must not forward auto repeat of
/// modifier keys (`keymap::is_modifier`).
#[derive(Default)]
pub struct InputState(Database);

impl InputState {
    pub fn encode(&mut self, events: Vec<InputEvent>) -> Vec<FastPathInputEvent> {
        let mut out = Vec::new();
        for event in events {
            let mut ops = Vec::with_capacity(2);
            match event {
                InputEvent::Key {
                    scancode,
                    extended,
                    down,
                } => {
                    let [low, _] = scancode.to_le_bytes();
                    let code = Scancode::from_u8(extended, low);
                    ops.push(if down {
                        Operation::KeyPressed(code)
                    } else {
                        Operation::KeyReleased(code)
                    });
                }
                InputEvent::Unicode { ch, down } => ops.push(if down {
                    Operation::UnicodeKeyPressed(ch)
                } else {
                    Operation::UnicodeKeyReleased(ch)
                }),
                InputEvent::MouseMove { x, y } => {
                    ops.push(Operation::MouseMove(MousePosition { x, y }));
                }
                InputEvent::MouseButton { button, down, x, y } => {
                    ops.push(Operation::MouseMove(MousePosition { x, y }));
                    let button = native(button);
                    ops.push(if down {
                        Operation::MouseButtonPressed(button)
                    } else {
                        Operation::MouseButtonReleased(button)
                    });
                }
                InputEvent::Wheel { delta_x, delta_y } => {
                    for (is_vertical, rotation_units) in [(true, delta_y), (false, delta_x)] {
                        if rotation_units != 0 {
                            ops.push(Operation::WheelRotations(WheelRotations {
                                is_vertical,
                                rotation_units,
                            }));
                        }
                    }
                }
                InputEvent::ReleaseAllKeys => {
                    out.extend(self.release_all());
                    continue;
                }
                InputEvent::Pause => {
                    out.extend(pause());
                    continue;
                }
            }
            out.extend(self.0.apply(ops));
        }
        out
    }

    /// Key-up for everything that is down (focus loss).
    pub fn release_all(&mut self) -> Vec<FastPathInputEvent> {
        self.0.release_all().into_vec()
    }

    /// Ctrl down, Alt down, Delete (extended) down, then up in reverse order.
    pub fn ctrl_alt_del(&mut self) -> Vec<FastPathInputEvent> {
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

fn native(button: Button) -> MouseButton {
    match button {
        Button::Left => MouseButton::Left,
        Button::Right => MouseButton::Right,
        Button::Middle => MouseButton::Middle,
        Button::X1 => MouseButton::X1,
        Button::X2 => MouseButton::X2,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(flags: KeyboardFlags, code: u8) -> FastPathInputEvent {
        FastPathInputEvent::KeyboardEvent(flags, code)
    }

    #[test]
    fn ctrl_alt_del_sequence_order() {
        let none = KeyboardFlags::empty();
        let ext = KeyboardFlags::EXTENDED;
        let up = KeyboardFlags::RELEASE;
        assert_eq!(
            InputState::default().ctrl_alt_del(),
            vec![
                key(none, 0x1D),
                key(none, 0x38),
                key(ext, 0x53),
                key(ext | up, 0x53),
                key(up, 0x38),
                key(up, 0x1D),
            ]
        );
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
        let down = InputEvent::Key {
            scancode: 0x1E,
            extended: false,
            down: true,
        };
        assert_eq!(state.encode(vec![down.clone()]).len(), 1);
        assert_eq!(
            state.encode(vec![down]),
            vec![
                key(KeyboardFlags::RELEASE, 0x1E),
                key(KeyboardFlags::empty(), 0x1E)
            ]
        );
        assert_eq!(state.encode(vec![InputEvent::ReleaseAllKeys]).len(), 1);
    }
}
