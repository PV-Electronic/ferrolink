//! Headings, muted captions and keyboard shortcut hints.

use egui::{Frame, Margin, Response, RichText, Stroke, Ui};

use crate::theme::{heading_font, metrics, palette, Platform};

/// Semibold heading for a group of controls, with more space above than below.
pub fn section_header(ui: &mut Ui, text: &str) -> Response {
    ui.add_space(metrics(Platform::current()).section_space);
    let font = heading_font(ui);
    let response = ui.label(RichText::new(text).font(font));
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_role(egui::accesskit::Role::Heading);
        node.set_label(text);
    });
    response
}

/// Secondary caption in the muted text colour.
pub fn muted_label(ui: &mut Ui, text: &str) -> Response {
    let colour = palette(ui.visuals().dark_mode).muted;
    ui.label(RichText::new(text).color(colour))
}

/// Keyboard shortcut in a small framed box, written the way the platform writes it.
pub fn kbd_hint(ui: &mut Ui, shortcut: &str) -> Response {
    let p = palette(ui.visuals().dark_mode);
    let mut text = kbd_text(shortcut);
    // Without the system font, the built-in ones lack ⇧ and ⌥.
    let font = egui::TextStyle::Small.resolve(ui.style());
    if !ui.fonts_mut(|f| text.chars().all(|c| f.has_glyph(&font, c))) {
        text = shortcut.replace("Ctrl", "Cmd");
    }
    Frame::new()
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(4)
        .inner_margin(Margin::symmetric(5, 1))
        .show(ui, |ui| {
            ui.label(RichText::new(text).small().color(p.muted))
        })
        .response
}

/// Shortcut text for the platform this binary runs on.
pub fn kbd_text(shortcut: &str) -> String {
    platform_shortcut(shortcut, cfg!(target_os = "macos"))
}

/// Turns "Ctrl+Shift+F" into "⇧⌘F" when `macos` is true; otherwise the text is unchanged.
/// `Ctrl` means the Command key on macOS.
pub fn platform_shortcut(shortcut: &str, macos: bool) -> String {
    if !macos {
        return shortcut.to_owned();
    }
    let mut key = shortcut;
    // Apple's order: Option, Shift, Command.
    let (mut option, mut shift, mut command) = ("", "", "");
    loop {
        if let Some(rest) = key.strip_prefix("Ctrl+") {
            (command, key) = ("⌘", rest);
        } else if let Some(rest) = key.strip_prefix("Shift+") {
            (shift, key) = ("⇧", rest);
        } else if let Some(rest) = key.strip_prefix("Alt+") {
            (option, key) = ("⌥", rest);
        } else {
            return format!("{option}{shift}{command}{key}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kbd_hint_platform_text() {
        assert_eq!(platform_shortcut("Ctrl+K", true), "⌘K");
        assert_eq!(platform_shortcut("Ctrl+Shift+F", true), "⇧⌘F");
        assert_eq!(platform_shortcut("Ctrl+Alt+End", true), "⌥⌘End");
        assert_eq!(platform_shortcut("Ctrl+,", true), "⌘,");
        assert_eq!(platform_shortcut("Ctrl++", true), "⌘+");
        assert_eq!(platform_shortcut("F5", true), "F5");
        assert_eq!(platform_shortcut("Ctrl+K", false), "Ctrl+K");
        let expected = if cfg!(target_os = "macos") {
            "⌘K"
        } else {
            "Ctrl+K"
        };
        assert_eq!(kbd_text("Ctrl+K"), expected);
    }
}
