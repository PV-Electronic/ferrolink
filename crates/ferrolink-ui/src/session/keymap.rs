//! Owned by T-019: winit key to RDP scancode table.
//!
//! Source of keys: `winit::keyboard::KeyCode` (the physical key, spike S1), so the same key
//! produces the same code on every OS. `scancode` returns the PC/AT scan code set 1 make code
//! and whether it carries the E0 prefix ("extended").
//!
//! Scancode mode: the client always sends scan codes and never Unicode text, so the server
//! applies its own keyboard layout. Dead keys and AltGr therefore work as on a physical
//! keyboard. `InputEvent::Unicode` is not produced in MVP; it is reserved for IME input later.
//!
//! Keyboard layout: the connection can choose a layout (`ConnectionSettings::keyboard_layout`).
//! When it does not, `keyboard_layout_klid` maps the OS locale, which is not the active keyboard
//! layout. A German user with a US keyboard gets the German layout unless they choose another.
//!
//! Pause is not a make code: `scancode` returns `None` for it and the caller sends the Pause
//! sequence (`InputEvent::Pause`).
//!
//! Logging: this module logs nothing. Key codes must never reach a log.

use winit::keyboard::KeyCode;

/// Returns the set-1 make code and the E0 flag for a physical key, or `None` when the key has no
/// RDP scan code. Pause returns `None` on purpose: the caller sends `InputEvent::Pause`.
#[must_use]
pub fn scancode(code: KeyCode) -> Option<(u16, bool)> {
    let (make, extended) = match code {
        KeyCode::KeyA => (0x1E, false),
        KeyCode::KeyB => (0x30, false),
        KeyCode::KeyC => (0x2E, false),
        KeyCode::KeyD => (0x20, false),
        KeyCode::KeyE => (0x12, false),
        KeyCode::KeyF => (0x21, false),
        KeyCode::KeyG => (0x22, false),
        KeyCode::KeyH => (0x23, false),
        KeyCode::KeyI => (0x17, false),
        KeyCode::KeyJ => (0x24, false),
        KeyCode::KeyK => (0x25, false),
        KeyCode::KeyL => (0x26, false),
        KeyCode::KeyM => (0x32, false),
        KeyCode::KeyN => (0x31, false),
        KeyCode::KeyO => (0x18, false),
        KeyCode::KeyP => (0x19, false),
        KeyCode::KeyQ => (0x10, false),
        KeyCode::KeyR => (0x13, false),
        KeyCode::KeyS => (0x1F, false),
        KeyCode::KeyT => (0x14, false),
        KeyCode::KeyU => (0x16, false),
        KeyCode::KeyV => (0x2F, false),
        KeyCode::KeyW => (0x11, false),
        KeyCode::KeyX => (0x2D, false),
        KeyCode::KeyY => (0x15, false),
        KeyCode::KeyZ => (0x2C, false),

        KeyCode::Digit1 => (0x02, false),
        KeyCode::Digit2 => (0x03, false),
        KeyCode::Digit3 => (0x04, false),
        KeyCode::Digit4 => (0x05, false),
        KeyCode::Digit5 => (0x06, false),
        KeyCode::Digit6 => (0x07, false),
        KeyCode::Digit7 => (0x08, false),
        KeyCode::Digit8 => (0x09, false),
        KeyCode::Digit9 => (0x0A, false),
        KeyCode::Digit0 => (0x0B, false),

        KeyCode::F1 => (0x3B, false),
        KeyCode::F2 => (0x3C, false),
        KeyCode::F3 => (0x3D, false),
        KeyCode::F4 => (0x3E, false),
        KeyCode::F5 => (0x3F, false),
        KeyCode::F6 => (0x40, false),
        KeyCode::F7 => (0x41, false),
        KeyCode::F8 => (0x42, false),
        KeyCode::F9 => (0x43, false),
        KeyCode::F10 => (0x44, false),
        KeyCode::F11 => (0x57, false),
        KeyCode::F12 => (0x58, false),
        KeyCode::F13 => (0x64, false),
        KeyCode::F14 => (0x65, false),
        KeyCode::F15 => (0x66, false),
        KeyCode::F16 => (0x67, false),
        KeyCode::F17 => (0x68, false),
        KeyCode::F18 => (0x69, false),
        KeyCode::F19 => (0x6A, false),
        KeyCode::F20 => (0x6B, false),
        KeyCode::F21 => (0x6C, false),
        KeyCode::F22 => (0x6D, false),
        KeyCode::F23 => (0x6E, false),
        KeyCode::F24 => (0x76, false),

        KeyCode::Escape => (0x01, false),
        KeyCode::Tab => (0x0F, false),
        KeyCode::CapsLock => (0x3A, false),
        KeyCode::ShiftLeft => (0x2A, false),
        KeyCode::ShiftRight => (0x36, false),
        KeyCode::ControlLeft => (0x1D, false),
        KeyCode::ControlRight => (0x1D, true),
        KeyCode::AltLeft => (0x38, false),
        KeyCode::AltRight => (0x38, true),
        KeyCode::SuperLeft => (0x5B, true),
        KeyCode::SuperRight => (0x5C, true),
        KeyCode::ContextMenu => (0x5D, true),
        KeyCode::Space => (0x39, false),
        KeyCode::Enter => (0x1C, false),
        KeyCode::Backspace => (0x0E, false),

        KeyCode::ArrowUp => (0x48, true),
        KeyCode::ArrowLeft => (0x4B, true),
        KeyCode::ArrowRight => (0x4D, true),
        KeyCode::ArrowDown => (0x50, true),
        KeyCode::Insert => (0x52, true),
        KeyCode::Delete => (0x53, true),
        KeyCode::Home => (0x47, true),
        KeyCode::End => (0x4F, true),
        KeyCode::PageUp => (0x49, true),
        KeyCode::PageDown => (0x51, true),

        KeyCode::Numpad0 => (0x52, false),
        KeyCode::Numpad1 => (0x4F, false),
        KeyCode::Numpad2 => (0x50, false),
        KeyCode::Numpad3 => (0x51, false),
        KeyCode::Numpad4 => (0x4B, false),
        KeyCode::Numpad5 => (0x4C, false),
        KeyCode::Numpad6 => (0x4D, false),
        KeyCode::Numpad7 => (0x47, false),
        KeyCode::Numpad8 => (0x48, false),
        KeyCode::Numpad9 => (0x49, false),
        KeyCode::NumpadAdd => (0x4E, false),
        KeyCode::NumpadSubtract => (0x4A, false),
        KeyCode::NumpadMultiply => (0x37, false),
        KeyCode::NumpadDivide => (0x35, true),
        KeyCode::NumpadDecimal => (0x53, false),
        KeyCode::NumpadEnter => (0x1C, true),
        KeyCode::NumLock => (0x45, false),
        KeyCode::ScrollLock => (0x46, false),
        KeyCode::PrintScreen => (0x37, true),
        // Pause has no make code: the caller sends InputEvent::Pause instead.
        KeyCode::Pause => return None,

        KeyCode::Minus => (0x0C, false),
        KeyCode::Equal => (0x0D, false),
        KeyCode::BracketLeft => (0x1A, false),
        KeyCode::BracketRight => (0x1B, false),
        KeyCode::Backslash => (0x2B, false),
        KeyCode::Semicolon => (0x27, false),
        KeyCode::Quote => (0x28, false),
        KeyCode::Backquote => (0x29, false),
        KeyCode::Comma => (0x33, false),
        KeyCode::Period => (0x34, false),
        KeyCode::Slash => (0x35, false),
        KeyCode::IntlBackslash => (0x56, false),
        KeyCode::IntlRo => (0x73, false),
        KeyCode::IntlYen => (0x7D, false),

        KeyCode::KanaMode => (0x70, false),
        KeyCode::Convert => (0x79, false),
        KeyCode::NonConvert => (0x7B, false),
        KeyCode::Lang1 => (0xF2, false),
        KeyCode::Lang2 => (0xF1, false),

        _ => return None,
    };
    Some((make, extended))
}

/// True for the eight held modifier keys (Shift, Control, Alt, Super, left and right).
/// The window does not auto-repeat these keys.
#[must_use]
pub fn is_modifier(code: KeyCode) -> bool {
    matches!(
        code,
        KeyCode::ShiftLeft
            | KeyCode::ShiftRight
            | KeyCode::ControlLeft
            | KeyCode::ControlRight
            | KeyCode::AltLeft
            | KeyCode::AltRight
            | KeyCode::SuperLeft
            | KeyCode::SuperRight
    )
}

/// Keyboard layout identifier (KLID) used as the RDP keyboard layout, from the OS locale.
/// Returns the US layout (0x0409) when the locale is unknown or not in the table.
#[must_use]
pub fn keyboard_layout_klid() -> u32 {
    klid_for_locale(sys_locale::get_locale().as_deref())
}

/// Layouts a user can pick, as (KLID, name), sorted by name.
pub const LAYOUTS: &[(u32, &str)] = &[
    (0x0405, "Czech"),
    (0x0406, "Danish"),
    (0x0813, "Dutch (Belgium)"),
    (0x0413, "Dutch (Netherlands)"),
    (0x0809, "English (UK)"),
    (0x0409, "English (US)"),
    (0x040B, "Finnish"),
    (0x080C, "French (Belgium)"),
    (0x1009, "French (Canada)"),
    (0x040C, "French (France)"),
    (0x0407, "German (Germany, Austria)"),
    (0x040E, "Hungarian"),
    (0x0410, "Italian"),
    (0x0414, "Norwegian"),
    (0x0415, "Polish"),
    (0x0416, "Portuguese (Brazil)"),
    (0x0816, "Portuguese (Portugal)"),
    (0x080A, "Spanish (Latin America)"),
    (0x040A, "Spanish (Spain)"),
    (0x041D, "Swedish"),
    (0x100C, "Swiss French"),
    (0x0807, "Swiss German"),
    (0x041F, "Turkish"),
];

/// The name of a layout in `LAYOUTS`, or `None` when the KLID is not in the list.
#[must_use]
pub fn layout_name(klid: u32) -> Option<&'static str> {
    LAYOUTS
        .iter()
        .find(|(id, _)| *id == klid)
        .map(|(_, name)| *name)
}

/// Maps a locale name such as `en-US`, `de_CH` or `fr_CH.UTF-8` to a KLID. `None` and unknown
/// locales give the US layout.
#[must_use]
pub fn klid_for_locale(locale: Option<&str>) -> u32 {
    let Some(locale) = locale else {
        return 0x0409;
    };
    let base = locale.split(['.', '@']).next().unwrap_or("");
    let parts: Vec<&str> = base.split(['-', '_']).collect();
    let language = parts.first().copied().unwrap_or("").to_ascii_lowercase();
    // The region is the last two-letter alphabetic part; a script such as "Hans" is skipped.
    let region = parts
        .iter()
        .skip(1)
        .rev()
        .find(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_alphabetic()))
        .map(|p| p.to_ascii_lowercase());
    klid_for_language_and_region(&language, region.as_deref())
}

/// The layout for a lower-case language and an optional lower-case region.
fn klid_for_language_and_region(language: &str, region: Option<&str>) -> u32 {
    match (region, language) {
        (Some("ch"), "fr" | "it") => 0x100C,
        (Some("ch" | "li"), _) => 0x0807,
        (Some("us"), "en") => 0x0409,
        (Some("gb" | "ie"), "en") => 0x0809,
        (Some("be"), "fr") => 0x080C,
        (Some("ca"), "fr") => 0x1009,
        (Some("be"), "nl") => 0x0813,
        (Some("br"), "pt") => 0x0416,
        (Some("es"), "es") => 0x040A,
        _ => klid_for_language(language, region),
    }
}

/// The layout for a language alone, used when the region does not decide it.
fn klid_for_language(language: &str, region: Option<&str>) -> u32 {
    match language {
        "de" => 0x0407,
        "gsw" => 0x0807,
        "fr" => 0x040C,
        "it" => 0x0410,
        "es" if region.is_none_or(|r| r == "es") => 0x040A,
        "es" => 0x080A,
        "nl" => 0x0413,
        "da" => 0x0406,
        "sv" => 0x041D,
        "nb" | "nn" | "no" => 0x0414,
        "fi" => 0x040B,
        "pl" => 0x0415,
        "cs" => 0x0405,
        "hu" => 0x040E,
        "tr" => 0x041F,
        "pt" => 0x0816,
        _ => 0x0409,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    /// Every key the table maps. KeyCode is not iterable, so the list is kept here by hand.
    const MAPPED: &[KeyCode] = &[
        KeyCode::KeyA,
        KeyCode::KeyB,
        KeyCode::KeyC,
        KeyCode::KeyD,
        KeyCode::KeyE,
        KeyCode::KeyF,
        KeyCode::KeyG,
        KeyCode::KeyH,
        KeyCode::KeyI,
        KeyCode::KeyJ,
        KeyCode::KeyK,
        KeyCode::KeyL,
        KeyCode::KeyM,
        KeyCode::KeyN,
        KeyCode::KeyO,
        KeyCode::KeyP,
        KeyCode::KeyQ,
        KeyCode::KeyR,
        KeyCode::KeyS,
        KeyCode::KeyT,
        KeyCode::KeyU,
        KeyCode::KeyV,
        KeyCode::KeyW,
        KeyCode::KeyX,
        KeyCode::KeyY,
        KeyCode::KeyZ,
        KeyCode::Digit0,
        KeyCode::Digit1,
        KeyCode::Digit2,
        KeyCode::Digit3,
        KeyCode::Digit4,
        KeyCode::Digit5,
        KeyCode::Digit6,
        KeyCode::Digit7,
        KeyCode::Digit8,
        KeyCode::Digit9,
        KeyCode::F1,
        KeyCode::F2,
        KeyCode::F3,
        KeyCode::F4,
        KeyCode::F5,
        KeyCode::F6,
        KeyCode::F7,
        KeyCode::F8,
        KeyCode::F9,
        KeyCode::F10,
        KeyCode::F11,
        KeyCode::F12,
        KeyCode::F13,
        KeyCode::F14,
        KeyCode::F15,
        KeyCode::F16,
        KeyCode::F17,
        KeyCode::F18,
        KeyCode::F19,
        KeyCode::F20,
        KeyCode::F21,
        KeyCode::F22,
        KeyCode::F23,
        KeyCode::F24,
        KeyCode::Escape,
        KeyCode::Tab,
        KeyCode::CapsLock,
        KeyCode::ShiftLeft,
        KeyCode::ShiftRight,
        KeyCode::ControlLeft,
        KeyCode::ControlRight,
        KeyCode::AltLeft,
        KeyCode::AltRight,
        KeyCode::SuperLeft,
        KeyCode::SuperRight,
        KeyCode::ContextMenu,
        KeyCode::Space,
        KeyCode::Enter,
        KeyCode::Backspace,
        KeyCode::ArrowUp,
        KeyCode::ArrowDown,
        KeyCode::ArrowLeft,
        KeyCode::ArrowRight,
        KeyCode::Insert,
        KeyCode::Delete,
        KeyCode::Home,
        KeyCode::End,
        KeyCode::PageUp,
        KeyCode::PageDown,
        KeyCode::Numpad0,
        KeyCode::Numpad1,
        KeyCode::Numpad2,
        KeyCode::Numpad3,
        KeyCode::Numpad4,
        KeyCode::Numpad5,
        KeyCode::Numpad6,
        KeyCode::Numpad7,
        KeyCode::Numpad8,
        KeyCode::Numpad9,
        KeyCode::NumpadAdd,
        KeyCode::NumpadSubtract,
        KeyCode::NumpadMultiply,
        KeyCode::NumpadDivide,
        KeyCode::NumpadDecimal,
        KeyCode::NumpadEnter,
        KeyCode::NumLock,
        KeyCode::ScrollLock,
        KeyCode::PrintScreen,
        KeyCode::Minus,
        KeyCode::Equal,
        KeyCode::BracketLeft,
        KeyCode::BracketRight,
        KeyCode::Backslash,
        KeyCode::Semicolon,
        KeyCode::Quote,
        KeyCode::Backquote,
        KeyCode::Comma,
        KeyCode::Period,
        KeyCode::Slash,
        KeyCode::IntlBackslash,
        KeyCode::IntlRo,
        KeyCode::IntlYen,
        KeyCode::KanaMode,
        KeyCode::Convert,
        KeyCode::NonConvert,
        KeyCode::Lang1,
        KeyCode::Lang2,
    ];

    fn code_of(key: KeyCode) -> (u16, bool) {
        scancode(key).unwrap_or_else(|| panic!("no scan code for a mapped key"))
    }

    #[test]
    fn letters_map() {
        let expected = [
            (KeyCode::KeyA, 0x1E),
            (KeyCode::KeyB, 0x30),
            (KeyCode::KeyC, 0x2E),
            (KeyCode::KeyD, 0x20),
            (KeyCode::KeyE, 0x12),
            (KeyCode::KeyF, 0x21),
            (KeyCode::KeyG, 0x22),
            (KeyCode::KeyH, 0x23),
            (KeyCode::KeyI, 0x17),
            (KeyCode::KeyJ, 0x24),
            (KeyCode::KeyK, 0x25),
            (KeyCode::KeyL, 0x26),
            (KeyCode::KeyM, 0x32),
            (KeyCode::KeyN, 0x31),
            (KeyCode::KeyO, 0x18),
            (KeyCode::KeyP, 0x19),
            (KeyCode::KeyQ, 0x10),
            (KeyCode::KeyR, 0x13),
            (KeyCode::KeyS, 0x1F),
            (KeyCode::KeyT, 0x14),
            (KeyCode::KeyU, 0x16),
            (KeyCode::KeyV, 0x2F),
            (KeyCode::KeyW, 0x11),
            (KeyCode::KeyX, 0x2D),
            (KeyCode::KeyY, 0x15),
            (KeyCode::KeyZ, 0x2C),
        ];
        for (key, make) in expected {
            assert_eq!(code_of(key), (make, false), "letter {key:?}");
        }
        assert_eq!(code_of(KeyCode::Digit1), (0x02, false));
        assert_eq!(code_of(KeyCode::Digit0), (0x0B, false));
    }

    #[test]
    fn arrows_are_extended() {
        for key in [
            KeyCode::ArrowUp,
            KeyCode::ArrowDown,
            KeyCode::ArrowLeft,
            KeyCode::ArrowRight,
            KeyCode::Insert,
            KeyCode::Delete,
            KeyCode::Home,
            KeyCode::End,
            KeyCode::PageUp,
            KeyCode::PageDown,
        ] {
            assert!(code_of(key).1, "{key:?} must be extended");
        }
        assert_eq!(code_of(KeyCode::ArrowUp), (0x48, true));
        assert_eq!(code_of(KeyCode::ArrowLeft), (0x4B, true));
    }

    #[test]
    fn right_ctrl_extended() {
        assert_eq!(code_of(KeyCode::ControlRight), (0x1D, true));
        assert_eq!(code_of(KeyCode::ControlLeft), (0x1D, false));
        assert_eq!(code_of(KeyCode::AltRight), (0x38, true));
        assert_eq!(code_of(KeyCode::AltLeft), (0x38, false));
    }

    #[test]
    fn numpad_enter_extended() {
        assert_eq!(code_of(KeyCode::NumpadEnter), (0x1C, true));
        assert_eq!(code_of(KeyCode::Enter), (0x1C, false));
        assert_eq!(code_of(KeyCode::NumpadDivide), (0x35, true));
        assert_eq!(code_of(KeyCode::Slash), (0x35, false));
    }

    #[test]
    fn intl_backslash_0x56() {
        assert_eq!(code_of(KeyCode::IntlBackslash), (0x56, false));
    }

    #[test]
    fn pause_is_none() {
        assert_eq!(scancode(KeyCode::Pause), None);
    }

    #[test]
    fn every_mapped_code_unique() {
        let mut seen = HashSet::new();
        for &key in MAPPED {
            let pair = code_of(key);
            assert!(seen.insert(pair), "{key:?} repeats the code {pair:?}");
        }
        assert_eq!(seen.len(), MAPPED.len());
    }

    #[test]
    fn modifiers_are_recognised() {
        for key in [
            KeyCode::ShiftLeft,
            KeyCode::ShiftRight,
            KeyCode::ControlLeft,
            KeyCode::ControlRight,
            KeyCode::AltLeft,
            KeyCode::AltRight,
            KeyCode::SuperLeft,
            KeyCode::SuperRight,
        ] {
            assert!(is_modifier(key), "{key:?} is a modifier");
        }
        assert!(!is_modifier(KeyCode::KeyA));
        assert!(!is_modifier(KeyCode::CapsLock));
        assert!(!is_modifier(KeyCode::Enter));
    }

    #[test]
    fn klid_defaults_to_us() {
        assert_eq!(klid_for_locale(None), 0x0409);
        assert_eq!(klid_for_locale(Some("xx-YY")), 0x0409);
        assert_eq!(klid_for_locale(Some("en-US")), 0x0409);
        assert_eq!(klid_for_locale(Some("de-DE")), 0x0407);
        assert_eq!(klid_for_locale(Some("de_CH")), 0x0807);
        assert_eq!(klid_for_locale(Some("nl-NL")), 0x0413);
        // Whatever the host reports, the result is one of the listed identifiers.
        let klid = keyboard_layout_klid();
        assert!(layout_name(klid).is_some(), "unexpected KLID {klid:#06x}");
    }

    #[test]
    fn swiss_and_austrian_locales() {
        assert_eq!(klid_for_locale(Some("de-AT")), 0x0407);
        assert_eq!(klid_for_locale(Some("fr-CH")), 0x100C);
        assert_eq!(klid_for_locale(Some("it-CH")), 0x100C);
        assert_eq!(klid_for_locale(Some("en-CH")), 0x0807);
        assert_eq!(klid_for_locale(Some("de-LI")), 0x0807);
        assert_eq!(klid_for_locale(Some("fr_CH.UTF-8")), 0x100C);
        assert_eq!(klid_for_locale(Some("de-CH-1996")), 0x0807);
    }

    #[test]
    fn unknown_region_uses_the_language() {
        assert_eq!(klid_for_locale(Some("fr-XX")), 0x040C);
        assert_eq!(klid_for_locale(Some("es-MX")), 0x080A);
        assert_eq!(klid_for_locale(Some("es-ES")), 0x040A);
        assert_eq!(klid_for_locale(Some("pt-PT")), 0x0816);
        assert_eq!(klid_for_locale(Some("en-AU")), 0x0409);
        assert_eq!(klid_for_locale(Some("de-ZZ")), 0x0407);
        assert_eq!(klid_for_locale(Some("sv-SE")), 0x041D);
        assert_eq!(klid_for_locale(Some("nb_NO.UTF-8@x")), 0x0414);
        // A script is not a region, so the language decides.
        assert_eq!(klid_for_locale(Some("de-Latn")), 0x0407);
        assert_eq!(klid_for_locale(Some("zh-Hans-CN")), 0x0409);
        assert_eq!(klid_for_locale(Some("EN-gb")), 0x0809);
    }

    #[test]
    fn every_locale_result_is_in_the_layout_list() {
        let locales = [
            "de-AT", "fr-CH", "it-CH", "en-CH", "de-LI", "fr-XX", "es-MX", "es-ES", "pt-PT",
            "pt-BR", "en-IE", "fr-BE", "fr-CA", "nl-BE", "gsw-CH", "nb-NO", "nn-NO", "no-NO",
            "da-DK", "sv-SE", "fi-FI", "pl-PL", "cs-CZ", "hu-HU", "tr-TR", "it-IT", "xx-YY",
        ];
        for locale in locales {
            let klid = klid_for_locale(Some(locale));
            assert!(layout_name(klid).is_some(), "{locale} gives {klid:#06x}");
        }
        assert!(layout_name(0x1234).is_none());
    }

    #[test]
    fn layout_ids_are_unique() {
        let mut ids = std::collections::HashSet::new();
        for (id, _) in LAYOUTS {
            assert!(ids.insert(*id), "KLID {id:#06x} is listed twice");
        }
        assert_eq!(ids.len(), LAYOUTS.len());
        let names: Vec<&str> = LAYOUTS.iter().map(|(_, name)| *name).collect();
        let mut sorted = names.clone();
        sorted.sort_unstable();
        assert_eq!(names, sorted, "LAYOUTS must be sorted by name");
    }
}
