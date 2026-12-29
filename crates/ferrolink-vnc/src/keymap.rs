//! Maps local keys to X11 keysyms, the values a VNC KeyEvent carries.
//!
//! Keys come as PC set-1 scan codes (the same list `ferrolink-ui` produces). Printable keys map
//! to their US unshifted keysym, so the server applies its own layout and Shift.

use crate::config::KeyMapping;

/// Pause/Break, sent as a down and up pair.
pub(crate) const PAUSE: u32 = 0xFF13;
/// AltGr (extended Alt).
const ALTGR: u32 = 0xFE03;

/// Keysym for a scan code (`extended` = E0 prefix), or `None` for keys that have no keysym.
pub(crate) fn scancode_keysym(scancode: u16, extended: bool, keys: &KeyMapping) -> Option<u32> {
    modifier_keysym(scancode, extended, keys)
        .or_else(|| editing_keysym(scancode, extended))
        .or_else(|| keypad_keysym(scancode, extended))
        .or_else(|| function_keysym(scancode))
        .or_else(|| intl_keysym(scancode))
        .or_else(|| printable_keysym(scancode, extended))
}

/// Keysym for a typed character. `\n` is Return and `\t` is Tab.
pub(crate) fn unicode_keysym(ch: char) -> u32 {
    match ch {
        '\n' => 0xFF0D,
        '\t' => 0xFF09,
        _ => {
            let code = u32::from(ch);
            if (0x20..=0xFF).contains(&code) {
                code
            } else {
                0x0100_0000 + code
            }
        }
    }
}

fn modifier_keysym(scancode: u16, extended: bool, keys: &KeyMapping) -> Option<u32> {
    match (scancode, extended) {
        (0x2A, false) => Some(0xFFE1),
        (0x36, false) => Some(0xFFE2),
        (0x1D, false) => Some(0xFFE3),
        (0x1D, true) => Some(0xFFE4),
        (0x3A, _) => Some(0xFFE5),
        (0x38, false) => Some(keys.option),
        (0x38, true) => Some(ALTGR),
        (0x5B | 0x5C, true) => Some(keys.command),
        _ => None,
    }
}

fn editing_keysym(scancode: u16, extended: bool) -> Option<u32> {
    match (scancode, extended) {
        (0x01, false) => Some(0xFF1B),
        (0x0E, false) => Some(0xFF08),
        (0x0F, false) => Some(0xFF09),
        (0x1C, false) => Some(0xFF0D),
        (0x37, true) => Some(0xFF61),
        (0x5D, true) => Some(0xFF67),
        (0x47, true) => Some(0xFF50),
        (0x48, true) => Some(0xFF52),
        (0x49, true) => Some(0xFF55),
        (0x4B, true) => Some(0xFF51),
        (0x4D, true) => Some(0xFF53),
        (0x4F, true) => Some(0xFF57),
        (0x50, true) => Some(0xFF54),
        (0x51, true) => Some(0xFF56),
        (0x52, true) => Some(0xFF63),
        (0x53, true) => Some(0xFFFF),
        _ => None,
    }
}

fn keypad_keysym(scancode: u16, extended: bool) -> Option<u32> {
    if extended {
        return match scancode {
            0x35 => Some(0xFFAF),
            0x1C => Some(0xFF8D),
            _ => None,
        };
    }
    match scancode {
        0x37 => Some(0xFFAA),
        0x4A => Some(0xFFAD),
        0x4E => Some(0xFFAB),
        0x53 => Some(0xFFAE),
        0x45 => Some(0xFF7F),
        0x46 => Some(0xFF14),
        0x47 => Some(0xFFB7),
        0x48 => Some(0xFFB8),
        0x49 => Some(0xFFB9),
        0x4B => Some(0xFFB4),
        0x4C => Some(0xFFB5),
        0x4D => Some(0xFFB6),
        0x4F => Some(0xFFB1),
        0x50 => Some(0xFFB2),
        0x51 => Some(0xFFB3),
        0x52 => Some(0xFFB0),
        _ => None,
    }
}

fn function_keysym(scancode: u16) -> Option<u32> {
    match scancode {
        0x3B..=0x44 => Some(0xFFBE + u32::from(scancode - 0x3B)),
        0x57 => Some(0xFFC8),
        0x58 => Some(0xFFC9),
        0x64..=0x6E => Some(0xFFCA + u32::from(scancode - 0x64)),
        0x76 => Some(0xFFD5),
        _ => None,
    }
}

fn intl_keysym(scancode: u16) -> Option<u32> {
    match scancode {
        0x56 => Some(0x3C),
        0x73 => Some(0x5C),
        0x7D => Some(0xA5),
        0x70 => Some(0xFF27),
        0x79 => Some(0xFF23),
        0x7B => Some(0xFF22),
        0xF2 => Some(0xFF31),
        0xF1 => Some(0xFF34),
        _ => None,
    }
}

/// US unshifted characters of the main keyboard block, by scan code.
const PRINTABLE: &[(u16, char)] = &[
    (0x02, '1'),
    (0x03, '2'),
    (0x04, '3'),
    (0x05, '4'),
    (0x06, '5'),
    (0x07, '6'),
    (0x08, '7'),
    (0x09, '8'),
    (0x0A, '9'),
    (0x0B, '0'),
    (0x0C, '-'),
    (0x0D, '='),
    (0x10, 'q'),
    (0x11, 'w'),
    (0x12, 'e'),
    (0x13, 'r'),
    (0x14, 't'),
    (0x15, 'y'),
    (0x16, 'u'),
    (0x17, 'i'),
    (0x18, 'o'),
    (0x19, 'p'),
    (0x1A, '['),
    (0x1B, ']'),
    (0x1E, 'a'),
    (0x1F, 's'),
    (0x20, 'd'),
    (0x21, 'f'),
    (0x22, 'g'),
    (0x23, 'h'),
    (0x24, 'j'),
    (0x25, 'k'),
    (0x26, 'l'),
    (0x27, ';'),
    (0x28, '\''),
    (0x29, '`'),
    (0x2B, '\\'),
    (0x2C, 'z'),
    (0x2D, 'x'),
    (0x2E, 'c'),
    (0x2F, 'v'),
    (0x30, 'b'),
    (0x31, 'n'),
    (0x32, 'm'),
    (0x33, ','),
    (0x34, '.'),
    (0x35, '/'),
    (0x39, ' '),
];

fn printable_keysym(scancode: u16, extended: bool) -> Option<u32> {
    if extended {
        return None;
    }
    PRINTABLE
        .iter()
        .find(|(code, _)| *code == scancode)
        .map(|(_, ch)| u32::from(*ch))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_digits_and_modifiers() {
        let keys = KeyMapping::default();
        assert_eq!(scancode_keysym(0x1E, false, &keys), Some(u32::from(b'a')));
        assert_eq!(scancode_keysym(0x02, false, &keys), Some(u32::from(b'1')));
        assert_eq!(scancode_keysym(0x2A, false, &keys), Some(0xFFE1));
        assert_eq!(scancode_keysym(0x1D, true, &keys), Some(0xFFE4));
        assert_eq!(scancode_keysym(0x5B, true, &keys), Some(keys.command));
        assert_eq!(scancode_keysym(0x38, false, &keys), Some(keys.option));
        assert_eq!(scancode_keysym(0x38, true, &keys), Some(0xFE03));
    }

    #[test]
    fn extended_flag_separates_keypad_and_navigation() {
        let keys = KeyMapping::default();
        assert_eq!(scancode_keysym(0x47, false, &keys), Some(0xFFB7));
        assert_eq!(scancode_keysym(0x47, true, &keys), Some(0xFF50));
        assert_eq!(scancode_keysym(0x35, true, &keys), Some(0xFFAF));
        assert_eq!(scancode_keysym(0x35, false, &keys), Some(u32::from(b'/')));
        assert_eq!(scancode_keysym(0x37, true, &keys), Some(0xFF61));
        assert_eq!(scancode_keysym(0x58, false, &keys), Some(0xFFC9));
        assert_eq!(scancode_keysym(0x76, false, &keys), Some(0xFFD5));
    }

    #[test]
    fn unknown_codes_have_no_keysym() {
        let keys = KeyMapping::default();
        assert_eq!(scancode_keysym(0x7F, false, &keys), None);
        assert_eq!(unicode_keysym('\n'), 0xFF0D);
        assert_eq!(unicode_keysym('ä'), 0xE4);
        assert_eq!(unicode_keysym('€'), 0x0100_20AC);
    }
}
