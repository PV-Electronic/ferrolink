//! Owned by T-027: operating system integration.

use std::path::PathBuf;

/// Starts collecting files the OS asks the application to open. Call before the event loop runs
/// (`run_app` / `run_native`); `wake` runs when files arrived. Does nothing off macOS.
pub fn install_open_handler(wake: impl Fn() + Send + Sync + 'static) {
    crate::platform::install_open_handler(wake);
}

/// Returns and clears the files received so far. Never blocks. Always empty off macOS.
pub fn take_opened_files() -> Vec<PathBuf> {
    crate::platform::take_opened_files()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    /// Reads a file from the repository `packaging/` folder.
    fn packaging_file(relative: &str) -> String {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packaging")
            .join(relative);
        std::fs::read_to_string(&path)
            .unwrap_or_else(|err| panic!("cannot read {}: {err}", path.display()))
    }

    #[test]
    fn desktop_file_valid() {
        let text = packaging_file("linux/ferrolink.desktop");
        let mut in_entry = false;
        let mut keys: Vec<(String, String)> = Vec::new();
        for line in text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
        {
            if let Some(section) = line.strip_prefix('[') {
                in_entry = section == "Desktop Entry]";
                continue;
            }
            if in_entry {
                if let Some((key, value)) = line.split_once('=') {
                    keys.push((key.trim().to_owned(), value.trim().to_owned()));
                }
            }
        }
        let value = |name: &str| {
            keys.iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.as_str())
        };
        assert_eq!(value("Type"), Some("Application"));
        assert_eq!(value("Exec"), Some("ferrolink %f"));
        assert!(value("Name").is_some_and(|name| !name.is_empty()));
        let mime = value("MimeType").unwrap_or_default();
        assert!(
            mime.split(';').any(|item| item == "application/x-rdp"),
            "MimeType lacks application/x-rdp: {mime}"
        );
        let mime_xml = packaging_file("linux/ferrolink-mime.xml");
        assert!(mime_xml.contains(r#"type="application/x-rdp""#));
        assert!(mime_xml.contains(r#"pattern="*.rdp""#));
    }

    #[test]
    fn plist_has_rdp_type() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packaging/macos/Info.plist");
        let value = plist::Value::from_file(&path)
            .unwrap_or_else(|err| panic!("cannot parse {}: {err}", path.display()));
        let root = value
            .as_dictionary()
            .expect("Info.plist root is a dictionary");
        let types = root
            .get("CFBundleDocumentTypes")
            .and_then(plist::Value::as_array)
            .expect("CFBundleDocumentTypes is an array");
        let rdp = types
            .iter()
            .filter_map(plist::Value::as_dictionary)
            .find(|doc| {
                doc.get("CFBundleTypeExtensions")
                    .and_then(plist::Value::as_array)
                    .is_some_and(|exts| exts.iter().any(|e| e.as_string() == Some("rdp")))
            })
            .expect("a document type handles the rdp extension");
        assert_eq!(
            rdp.get("CFBundleTypeRole")
                .and_then(plist::Value::as_string),
            Some("Viewer")
        );
        let content_types = rdp
            .get("LSItemContentTypes")
            .and_then(plist::Value::as_array)
            .expect("LSItemContentTypes is an array");
        assert!(content_types
            .iter()
            .any(|t| t.as_string() == Some("com.microsoft.rdp")));
    }
}
