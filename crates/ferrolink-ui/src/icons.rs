//! The application icon and the separate icon of a remote session window. The sources are in
//! `packaging/icons`.

/// Icon of the launcher.
pub(crate) const APP_PNG: &[u8] = include_bytes!("../../../packaging/icons/app-256.png");
/// Icon of a session window.
pub(crate) const SESSION_PNG: &[u8] = include_bytes!("../../../packaging/icons/session-256.png");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_icons_decode_and_differ() {
        let app = eframe::icon_data::from_png_bytes(APP_PNG).expect("app icon");
        let session = eframe::icon_data::from_png_bytes(SESSION_PNG).expect("session icon");
        assert_eq!((app.width, app.height), (256, 256));
        assert_eq!((session.width, session.height), (256, 256));
        assert_ne!(app.rgba, session.rgba);
    }
}
