//! Turns local input events into client messages, and tracks what is held down.

use std::collections::HashMap;

use ferrolink_session::{InputEvent, MouseButton};

use crate::config::KeyMapping;
use crate::keymap::{scancode_keysym, unicode_keysym, PAUSE};
use crate::messages::{key_event, pointer_event};

const WHEEL_UNIT: i32 = 120;
const BUTTON_LEFT: u8 = 1;
const BUTTON_MIDDLE: u8 = 2;
const BUTTON_RIGHT: u8 = 4;
const WHEEL_UP: u8 = 8;
const WHEEL_DOWN: u8 = 16;
const WHEEL_LEFT: u8 = 32;
const WHEEL_RIGHT: u8 = 64;
const CTRL_L: u32 = 0xFFE3;
const DELETE: u32 = 0xFFFF;

/// A key that is held down, for release.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum KeyId {
    Scan(u16, bool),
    Char(char),
}

/// Input state of one session: held keys, mouse buttons and wheel remainders.
pub(crate) struct Input {
    keys: KeyMapping,
    pressed: HashMap<KeyId, u32>,
    buttons: u8,
    x: u16,
    y: u16,
    wheel_x: i32,
    wheel_y: i32,
}

impl Input {
    /// Empty state with the given Mac key mapping.
    pub(crate) fn new(keys: KeyMapping) -> Self {
        Self {
            keys,
            pressed: HashMap::new(),
            buttons: 0,
            x: 0,
            y: 0,
            wheel_x: 0,
            wheel_y: 0,
        }
    }

    /// Appends the messages for one local event to `out`. Keys without a keysym are ignored.
    pub(crate) fn event(&mut self, event: InputEvent, out: &mut Vec<u8>) {
        match event {
            InputEvent::Key {
                scancode,
                extended,
                down,
            } => self.key(KeyId::Scan(scancode, extended), down, out, |keys| {
                scancode_keysym(scancode, extended, keys)
            }),
            InputEvent::Unicode { ch, down } => {
                self.key(KeyId::Char(ch), down, out, |_| Some(unicode_keysym(ch)));
            }
            InputEvent::MouseMove { x, y } => {
                self.x = x;
                self.y = y;
                self.pointer(out);
            }
            InputEvent::MouseButton { button, down, x, y } => {
                self.x = x;
                self.y = y;
                let bit = match button {
                    MouseButton::Left => BUTTON_LEFT,
                    MouseButton::Middle => BUTTON_MIDDLE,
                    MouseButton::Right => BUTTON_RIGHT,
                    MouseButton::X1 | MouseButton::X2 => return,
                };
                if down {
                    self.buttons |= bit;
                } else {
                    self.buttons &= !bit;
                }
                self.pointer(out);
            }
            InputEvent::Wheel { delta_x, delta_y } => self.wheel(delta_x, delta_y, out),
            InputEvent::ReleaseAllKeys => self.release_all(out),
            InputEvent::Pause => {
                out.extend_from_slice(&key_event(PAUSE, true));
                out.extend_from_slice(&key_event(PAUSE, false));
            }
        }
    }

    /// Releases every held key and mouse button, for focus loss and disconnect.
    pub(crate) fn release_all(&mut self, out: &mut Vec<u8>) {
        for (_, keysym) in self.pressed.drain() {
            out.extend_from_slice(&key_event(keysym, false));
        }
        if self.buttons != 0 {
            self.buttons = 0;
            self.pointer(out);
        }
    }

    /// Ctrl, Alt and Delete down, then up, in that order.
    pub(crate) fn ctrl_alt_del(&self, out: &mut Vec<u8>) {
        let keys = [CTRL_L, self.keys.option, DELETE];
        for keysym in keys {
            out.extend_from_slice(&key_event(keysym, true));
        }
        for keysym in keys {
            out.extend_from_slice(&key_event(keysym, false));
        }
    }

    fn key(
        &mut self,
        id: KeyId,
        down: bool,
        out: &mut Vec<u8>,
        keysym_of: impl FnOnce(&KeyMapping) -> Option<u32>,
    ) {
        if down {
            let Some(keysym) = keysym_of(&self.keys) else {
                return;
            };
            self.pressed.insert(id, keysym);
            out.extend_from_slice(&key_event(keysym, true));
        } else {
            let keysym = self.pressed.remove(&id).or_else(|| keysym_of(&self.keys));
            if let Some(keysym) = keysym {
                out.extend_from_slice(&key_event(keysym, false));
            }
        }
    }

    fn pointer(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&pointer_event(self.buttons, self.x, self.y));
    }

    /// One press and release per 120 units; the remainder stays for the next event.
    fn wheel(&mut self, delta_x: i16, delta_y: i16, out: &mut Vec<u8>) {
        self.wheel_y += i32::from(delta_y);
        self.wheel_x += i32::from(delta_x);
        while self.wheel_y >= WHEEL_UNIT {
            self.wheel_y -= WHEEL_UNIT;
            self.click(WHEEL_UP, out);
        }
        while self.wheel_y <= -WHEEL_UNIT {
            self.wheel_y += WHEEL_UNIT;
            self.click(WHEEL_DOWN, out);
        }
        while self.wheel_x >= WHEEL_UNIT {
            self.wheel_x -= WHEEL_UNIT;
            self.click(WHEEL_RIGHT, out);
        }
        while self.wheel_x <= -WHEEL_UNIT {
            self.wheel_x += WHEEL_UNIT;
            self.click(WHEEL_LEFT, out);
        }
    }

    fn click(&self, bit: u8, out: &mut Vec<u8>) {
        out.extend_from_slice(&pointer_event(self.buttons | bit, self.x, self.y));
        self.pointer(out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> Input {
        Input::new(KeyMapping::default())
    }

    #[test]
    fn release_all_releases_held_keys() {
        let mut input = input();
        let mut out = Vec::new();
        input.event(
            InputEvent::Key {
                scancode: 0x1E,
                extended: false,
                down: true,
            },
            &mut out,
        );
        assert_eq!(out, key_event(u32::from(b'a'), true));
        out.clear();
        input.release_all(&mut out);
        assert_eq!(out, key_event(u32::from(b'a'), false));
        out.clear();
        input.release_all(&mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn release_all_releases_held_characters() {
        let mut input = input();
        let mut out = Vec::new();
        input.event(
            InputEvent::Unicode {
                ch: '@',
                down: true,
            },
            &mut out,
        );
        assert_eq!(out, key_event(u32::from(b'@'), true));
        out.clear();
        input.release_all(&mut out);
        assert_eq!(out, key_event(u32::from(b'@'), false));
        out.clear();
        // The release after the reset sends nothing more.
        input.event(
            InputEvent::Unicode {
                ch: '@',
                down: false,
            },
            &mut out,
        );
        assert_eq!(out, key_event(u32::from(b'@'), false));
    }

    #[test]
    fn command_and_option_keys_use_the_mapping() {
        let keys = KeyMapping::default();
        // Command: the Windows key scan codes (Mac Command on a Windows client, Super on Linux).
        assert_eq!(scancode_keysym(0x5B, true, &keys), Some(0xFFEB));
        assert_eq!(scancode_keysym(0x5C, true, &keys), Some(0xFFEB));
        // Option: Alt scan code (Mac Option on a Windows client).
        assert_eq!(scancode_keysym(0x38, false, &keys), Some(0xFFE9));
        // A character typed with Command held: Command down, then the letter.
        let mut input = Input::new(keys);
        let mut out = Vec::new();
        input.event(
            InputEvent::Key {
                scancode: 0x5B,
                extended: true,
                down: true,
            },
            &mut out,
        );
        input.event(
            InputEvent::Unicode {
                ch: 'c',
                down: true,
            },
            &mut out,
        );
        let mut expected = key_event(0xFFEB, true).to_vec();
        expected.extend_from_slice(&key_event(u32::from(b'c'), true));
        assert_eq!(out, expected);
    }

    #[test]
    fn key_up_sends_the_same_keysym_as_down() {
        let mut input = input();
        let mut out = Vec::new();
        let up_down = |down| InputEvent::Key {
            scancode: 0x5B,
            extended: true,
            down,
        };
        input.event(up_down(true), &mut out);
        input.event(up_down(false), &mut out);
        let keysym = KeyMapping::default().command;
        let mut expected = key_event(keysym, true).to_vec();
        expected.extend_from_slice(&key_event(keysym, false));
        assert_eq!(out, expected);
    }

    #[test]
    fn wheel_accumulates_the_remainder() {
        let mut input = input();
        let mut out = Vec::new();
        input.event(
            InputEvent::Wheel {
                delta_x: 0,
                delta_y: 100,
            },
            &mut out,
        );
        assert!(out.is_empty());
        input.event(
            InputEvent::Wheel {
                delta_x: 0,
                delta_y: 30,
            },
            &mut out,
        );
        // One notch up: press with the up bit, then release.
        assert_eq!(out, [5, 8, 0, 0, 0, 0, 5, 0, 0, 0, 0, 0]);
        out.clear();
        input.event(
            InputEvent::Wheel {
                delta_x: 0,
                delta_y: -230,
            },
            &mut out,
        );
        // Remainder 10 - 230 = -220: one notch down, -100 stays.
        assert_eq!(out.len(), 12);
        assert_eq!(out[1], 16);
    }

    #[test]
    fn mouse_button_mask_tracks_presses() {
        let mut input = input();
        let mut out = Vec::new();
        input.event(
            InputEvent::MouseButton {
                button: MouseButton::Right,
                down: true,
                x: 10,
                y: 20,
            },
            &mut out,
        );
        assert_eq!(out, pointer_event(BUTTON_RIGHT, 10, 20));
        out.clear();
        input.event(
            InputEvent::MouseButton {
                button: MouseButton::X1,
                down: true,
                x: 10,
                y: 20,
            },
            &mut out,
        );
        assert!(out.is_empty());
    }
}
