//! Keyboard of a VNC session: characters follow the local layout, other keys stay scan codes.
//!
//! A VNC server knows keysyms, not the client's layout. A printable key is therefore sent as the
//! character the local layout makes of it (a Swiss German `Y` key types `z`). Everything else
//! (Enter, arrows, F keys, modifiers) stays a scan code, which the VNC crate maps to a keysym.
//!
//! This module is pure: `window.rs` turns winit events into [`KeyPress`] and sends the returned
//! events. It logs nothing, because the characters are typed text.

use std::collections::{HashMap, HashSet};

use ferrolink_session::InputEvent;
use winit::keyboard::KeyCode;

use super::keymap;

/// Modifiers that may be lifted on the server while a character is typed, in send order.
const LIFT_ORDER: [KeyCode; 4] = [
    KeyCode::ControlLeft,
    KeyCode::ControlRight,
    KeyCode::AltLeft,
    KeyCode::AltRight,
];

/// What the local layout makes of a key press.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Logical {
    /// A character the key produces (control characters are not typed).
    Char(char),
    /// A dead key: the composed character arrives with the next press.
    Dead,
    /// Any other key (Enter, arrows, F keys, modifiers).
    Other,
}

/// Operating system of the client, which decides which modifier is the Option layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientOs {
    /// macOS: Option produces the second layer.
    MacOs,
    /// Windows and Linux: AltGr (right Alt) produces the second layer.
    Other,
}

impl ClientOs {
    /// The operating system this build runs on.
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Other
        }
    }
}

/// One key event of the local keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyPress {
    /// Physical key.
    pub code: KeyCode,
    /// Character of the local layout with the current modifiers applied.
    pub logical: Logical,
    /// Character without modifiers (winit `key_without_modifiers`), used for Control and Command.
    pub base: Option<char>,
    /// Pressed (true) or released.
    pub down: bool,
    /// Auto repeat of a held key.
    pub repeat: bool,
}

/// Key state of one VNC session: held modifiers, characters sent per key and lifted modifiers.
#[derive(Debug)]
pub struct VncKeys {
    os: ClientOs,
    /// Modifier keys physically held.
    held: HashSet<KeyCode>,
    /// The character sent for each held key, so that its release matches its press.
    chars: HashMap<KeyCode, char>,
    /// Modifiers released on the server for the character being typed.
    lifted: Vec<KeyCode>,
}

impl VncKeys {
    /// Empty state for a client on `os`.
    pub fn new(os: ClientOs) -> Self {
        Self {
            os,
            held: HashSet::new(),
            chars: HashMap::new(),
            lifted: Vec::new(),
        }
    }

    /// Forgets every held key, for focus loss and for the shortcuts that release all keys.
    pub fn reset(&mut self) {
        self.held.clear();
        self.chars.clear();
        self.lifted.clear();
    }

    /// The events for one local key event.
    pub fn key(&mut self, press: KeyPress) -> Vec<InputEvent> {
        if keymap::is_modifier(press.code) {
            return self.modifier(press);
        }
        if press.down {
            self.press(press)
        } else {
            self.release(press)
        }
    }

    fn modifier(&mut self, press: KeyPress) -> Vec<InputEvent> {
        if press.down {
            // Modifiers do not auto repeat.
            if press.repeat {
                return Vec::new();
            }
            self.held.insert(press.code);
            return scan(press.code, true);
        }
        self.held.remove(&press.code);
        if let Some(pos) = self.lifted.iter().position(|code| *code == press.code) {
            // Already released on the server for a character; nothing more to send.
            self.lifted.swap_remove(pos);
            return Vec::new();
        }
        scan(press.code, false)
    }

    fn press(&mut self, press: KeyPress) -> Vec<InputEvent> {
        if press.repeat {
            if let Some(&ch) = self.chars.get(&press.code) {
                return vec![InputEvent::Unicode { ch, down: true }];
            }
        }
        match press.logical {
            Logical::Dead => Vec::new(),
            Logical::Char(logical) if is_typed(logical) => self.type_char(press, logical),
            _ => scan(press.code, true),
        }
    }

    fn release(&mut self, press: KeyPress) -> Vec<InputEvent> {
        if let Some(ch) = self.chars.remove(&press.code) {
            let mut out = vec![InputEvent::Unicode { ch, down: false }];
            out.extend(self.restore());
            return out;
        }
        match press.logical {
            // Never pressed as a character: nothing was sent for it.
            Logical::Dead => Vec::new(),
            Logical::Char(ch) if is_typed(ch) => Vec::new(),
            _ => scan(press.code, false),
        }
    }

    fn type_char(&mut self, press: KeyPress, logical: char) -> Vec<InputEvent> {
        let ch = self.character(logical, press.base);
        let mut out = self.lift();
        self.chars.insert(press.code, ch);
        out.push(InputEvent::Unicode { ch, down: true });
        out
    }

    /// The character to send: the layer's character, or the unmodified one under Control or Command.
    fn character(&self, logical: char, base: Option<char>) -> char {
        if !self.is_layer() && self.shortcut_held() {
            base.unwrap_or(logical)
        } else {
            logical
        }
    }

    /// True while the key that produces the second layer (Option, AltGr) is held.
    fn is_layer(&self) -> bool {
        match self.os {
            ClientOs::MacOs => self.held_any(is_alt) && !self.held_any(is_super),
            ClientOs::Other => self.held.contains(&KeyCode::AltRight),
        }
    }

    /// True while Control or Command is held, which turns a key into a shortcut.
    fn shortcut_held(&self) -> bool {
        self.held_any(is_ctrl) || self.held_any(is_super)
    }

    fn held_any(&self, test: fn(KeyCode) -> bool) -> bool {
        self.held.iter().any(|code| test(*code))
    }

    /// Releases the held Alt keys (and Control on Windows and Linux) on the server while a layer
    /// character is typed, so that the server types the character and not a shortcut.
    fn lift(&mut self) -> Vec<InputEvent> {
        let mut out = Vec::new();
        if !self.is_layer() {
            return out;
        }
        for code in LIFT_ORDER {
            let liftable = is_alt(code) || (self.os == ClientOs::Other && is_ctrl(code));
            if liftable && self.held.contains(&code) && !self.lifted.contains(&code) {
                out.extend(scan(code, false));
                self.lifted.push(code);
            }
        }
        out
    }

    /// Presses the lifted modifiers again once no character is held any more.
    fn restore(&mut self) -> Vec<InputEvent> {
        if !self.chars.is_empty() {
            return Vec::new();
        }
        let codes = std::mem::take(&mut self.lifted);
        codes
            .into_iter()
            .filter(|code| self.held.contains(code))
            .flat_map(|code| scan(code, true))
            .collect()
    }
}

/// A printable character, not a control character and not the space key (which stays a scan code).
fn is_typed(ch: char) -> bool {
    !ch.is_control() && ch != ' '
}

fn is_alt(code: KeyCode) -> bool {
    matches!(code, KeyCode::AltLeft | KeyCode::AltRight)
}

fn is_ctrl(code: KeyCode) -> bool {
    matches!(code, KeyCode::ControlLeft | KeyCode::ControlRight)
}

fn is_super(code: KeyCode) -> bool {
    matches!(code, KeyCode::SuperLeft | KeyCode::SuperRight)
}

/// The scan code event of a key, or nothing for a key without a scan code.
fn scan(code: KeyCode, down: bool) -> Vec<InputEvent> {
    keymap::scancode(code)
        .map(|(scancode, extended)| InputEvent::Key {
            scancode,
            extended,
            down,
        })
        .into_iter()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAC: ClientOs = ClientOs::MacOs;
    const WIN: ClientOs = ClientOs::Other;

    fn key(code: KeyCode, logical: Logical, base: Option<char>, down: bool) -> KeyPress {
        KeyPress {
            code,
            logical,
            base,
            down,
            repeat: false,
        }
    }

    fn ch(c: char) -> Logical {
        Logical::Char(c)
    }

    fn uni(c: char, down: bool) -> InputEvent {
        InputEvent::Unicode { ch: c, down }
    }

    fn sc(scancode: u16, extended: bool, down: bool) -> InputEvent {
        InputEvent::Key {
            scancode,
            extended,
            down,
        }
    }

    /// Presses and releases one character key with the given local character.
    fn tap(
        keys: &mut VncKeys,
        code: KeyCode,
        logical: char,
        base: Option<char>,
    ) -> Vec<InputEvent> {
        let mut out = keys.key(key(code, ch(logical), base, true));
        out.extend(keys.key(key(code, ch(logical), base, false)));
        out
    }

    #[test]
    fn swiss_german_z_and_y_are_swapped() {
        let mut keys = VncKeys::new(WIN);
        // The physical Y key of a Swiss German layout types z, and the Z key types y.
        assert_eq!(
            tap(&mut keys, KeyCode::KeyY, 'z', Some('y')),
            [uni('z', true), uni('z', false)]
        );
        assert_eq!(
            tap(&mut keys, KeyCode::KeyZ, 'y', Some('z')),
            [uni('y', true), uni('y', false)]
        );
    }

    #[test]
    fn swiss_umlauts_are_sent_as_characters() {
        let mut keys = VncKeys::new(WIN);
        assert_eq!(
            tap(&mut keys, KeyCode::Quote, 'ä', Some('ä')),
            [uni('ä', true), uni('ä', false)]
        );
        assert_eq!(
            tap(&mut keys, KeyCode::Semicolon, 'ö', Some('ö')),
            [uni('ö', true), uni('ö', false)]
        );
        assert_eq!(
            tap(&mut keys, KeyCode::BracketLeft, 'ü', Some('ü')),
            [uni('ü', true), uni('ü', false)]
        );
    }

    #[test]
    fn at_sign_with_altgr_on_windows_lifts_ctrl_and_alt() {
        let mut keys = VncKeys::new(WIN);
        // Windows sends a Control before AltGr.
        assert_eq!(
            keys.key(key(KeyCode::ControlLeft, Logical::Other, None, true)),
            [sc(0x1D, false, true)]
        );
        assert_eq!(
            keys.key(key(KeyCode::AltRight, Logical::Other, None, true)),
            [sc(0x38, true, true)]
        );
        // AltGr+2 types @. The server gets the character alone.
        let down = keys.key(key(KeyCode::Digit2, ch('@'), Some('2'), true));
        assert_eq!(
            down,
            [
                sc(0x1D, false, false),
                sc(0x38, true, false),
                uni('@', true)
            ]
        );
        let up = keys.key(key(KeyCode::Digit2, ch('@'), Some('2'), false));
        assert_eq!(
            up,
            [uni('@', false), sc(0x1D, false, true), sc(0x38, true, true)]
        );
    }

    #[test]
    fn at_sign_with_option_on_macos_lifts_option_only() {
        let mut keys = VncKeys::new(MAC);
        assert_eq!(
            keys.key(key(KeyCode::AltLeft, Logical::Other, None, true)),
            [sc(0x38, false, true)]
        );
        let down = keys.key(key(KeyCode::KeyG, ch('@'), Some('g'), true));
        assert_eq!(down, [sc(0x38, false, false), uni('@', true)]);
        let up = keys.key(key(KeyCode::KeyG, ch('@'), Some('g'), false));
        // Option is still held, so it comes back on the server.
        assert_eq!(up, [uni('@', false), sc(0x38, false, true)]);
        // Option released: the normal scan code path.
        assert_eq!(
            keys.key(key(KeyCode::AltLeft, Logical::Other, None, false)),
            [sc(0x38, false, false)]
        );
    }

    #[test]
    fn command_c_sends_the_unshifted_letter() {
        let mut keys = VncKeys::new(MAC);
        assert_eq!(
            keys.key(key(KeyCode::SuperLeft, Logical::Other, None, true)),
            [sc(0x5B, true, true)]
        );
        assert_eq!(
            tap(&mut keys, KeyCode::KeyC, 'c', Some('c')),
            [uni('c', true), uni('c', false)]
        );
        assert_eq!(
            keys.key(key(KeyCode::SuperLeft, Logical::Other, None, false)),
            [sc(0x5B, true, false)]
        );
    }

    #[test]
    fn control_c_keeps_control_held_and_sends_c() {
        let mut keys = VncKeys::new(WIN);
        assert_eq!(
            keys.key(key(KeyCode::ControlLeft, Logical::Other, None, true)),
            [sc(0x1D, false, true)]
        );
        // The layer character would be wrong here: Control is not a layer on Windows
        // without AltGr, so the unmodified letter is sent.
        assert_eq!(
            tap(&mut keys, KeyCode::KeyC, 'ç', Some('c')),
            [uni('c', true), uni('c', false)]
        );
    }

    #[test]
    fn left_alt_is_a_shortcut_not_a_layer_on_windows() {
        let mut keys = VncKeys::new(WIN);
        keys.key(key(KeyCode::AltLeft, Logical::Other, None, true));
        // Alt+F stays Alt held on the server: no lifting.
        assert_eq!(
            tap(&mut keys, KeyCode::KeyF, 'f', Some('f')),
            [uni('f', true), uni('f', false)]
        );
    }

    #[test]
    fn key_up_uses_the_character_sent_at_press() {
        let mut keys = VncKeys::new(WIN);
        assert_eq!(
            keys.key(key(KeyCode::KeyA, ch('a'), Some('a'), true)),
            [uni('a', true)]
        );
        keys.key(key(KeyCode::ShiftLeft, Logical::Other, None, true));
        // Shift changed the local character to A; the release still ends the a.
        assert_eq!(
            keys.key(key(KeyCode::KeyA, ch('A'), Some('a'), false)),
            [uni('a', false)]
        );
    }

    #[test]
    fn auto_repeat_sends_the_same_character_again() {
        let mut keys = VncKeys::new(WIN);
        keys.key(key(KeyCode::KeyA, ch('a'), Some('a'), true));
        let repeat = KeyPress {
            repeat: true,
            ..key(KeyCode::KeyA, ch('a'), Some('a'), true)
        };
        assert_eq!(keys.key(repeat), [uni('a', true)]);
        assert_eq!(
            keys.key(key(KeyCode::KeyA, ch('a'), Some('a'), false)),
            [uni('a', false)]
        );
    }

    #[test]
    fn dead_key_sends_nothing_and_the_composed_character_once() {
        let mut keys = VncKeys::new(WIN);
        let dead = key(KeyCode::BracketRight, Logical::Dead, Some('^'), true);
        assert!(keys.key(dead).is_empty());
        let dead_up = key(KeyCode::BracketRight, Logical::Dead, Some('^'), false);
        assert!(keys.key(dead_up).is_empty());
        assert_eq!(
            tap(&mut keys, KeyCode::KeyA, 'â', Some('a')),
            [uni('â', true), uni('â', false)]
        );
    }

    #[test]
    fn non_printing_keys_stay_scan_codes() {
        let mut keys = VncKeys::new(WIN);
        assert_eq!(
            keys.key(key(KeyCode::Enter, Logical::Other, None, true)),
            [sc(0x1C, false, true)]
        );
        assert_eq!(
            keys.key(key(KeyCode::Enter, Logical::Other, None, false)),
            [sc(0x1C, false, false)]
        );
        assert_eq!(
            keys.key(key(KeyCode::ArrowLeft, Logical::Other, None, true)),
            [sc(0x4B, true, true)]
        );
        // Space is sent as a scan code, as before.
        assert_eq!(
            keys.key(key(KeyCode::Space, ch(' '), Some(' '), true)),
            [sc(0x39, false, true)]
        );
    }

    #[test]
    fn release_after_focus_loss_sends_nothing_for_characters() {
        let mut keys = VncKeys::new(WIN);
        keys.key(key(KeyCode::KeyA, ch('a'), Some('a'), true));
        keys.key(key(KeyCode::ControlLeft, Logical::Other, None, true));
        keys.reset();
        // The release after the reset has no memory: no character is sent.
        assert!(keys
            .key(key(KeyCode::KeyA, ch('a'), Some('a'), false))
            .is_empty());
        // Control was forgotten too, so a new character is a plain character.
        assert_eq!(
            tap(&mut keys, KeyCode::KeyC, 'c', Some('c')),
            [uni('c', true), uni('c', false)]
        );
    }

    #[test]
    fn modifier_released_during_a_layer_character_is_not_sent_twice() {
        let mut keys = VncKeys::new(MAC);
        keys.key(key(KeyCode::AltLeft, Logical::Other, None, true));
        keys.key(key(KeyCode::KeyG, ch('@'), Some('g'), true));
        // Option released while the @ is still down: the server already has it up.
        assert!(keys
            .key(key(KeyCode::AltLeft, Logical::Other, None, false))
            .is_empty());
        // The @ release restores nothing, because Option is no longer held.
        assert_eq!(
            keys.key(key(KeyCode::KeyG, ch('@'), Some('g'), false)),
            [uni('@', false)]
        );
    }

    #[test]
    fn rdp_scan_code_path_is_unchanged() {
        // The RDP path does not use this module; its keys keep their scan codes.
        assert_eq!(keymap::scancode(KeyCode::KeyA), Some((0x1E, false)),);
        assert_eq!(keymap::scancode(KeyCode::SuperLeft), Some((0x5B, true)),);
    }
}
