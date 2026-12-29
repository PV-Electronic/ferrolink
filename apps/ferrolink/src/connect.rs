//! Turns a connect target into a `Connection` (saved, imported from a .rdp file or new) and
//! applies the command-line overrides.

use std::path::Path;

use ferrolink_cli::{ConnectArgs, ConnectTarget};
use ferrolink_core::model::{Connection, ConnectionSettings, Protocol};
use ferrolink_core::rdpfile::{self, RdpFile};
use ferrolink_core::store::Store;

/// A failed target resolution: the exit code and a message without secrets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    /// Process exit code (2 for bad or unknown input).
    pub exit: i32,
    /// Lowercase message for stderr.
    pub message: String,
}

impl Failure {
    fn bad_input(message: String) -> Self {
        Self { exit: 2, message }
    }
}

/// Resolves the target of a connect request. The returned warnings come from the .rdp import.
/// A new host is not saved here; the session saves it after a successful connect.
pub fn resolve_target(
    store: &Store,
    target: &ConnectTarget,
) -> Result<(Connection, Vec<String>), Failure> {
    match target {
        ConnectTarget::Host { host, port } => {
            // mstsc style and quick connect are RDP only: a saved VNC connection never answers.
            let mut conn = store
                .find_exact(host)
                .filter(|saved| saved.protocol == Protocol::Rdp)
                .cloned()
                .unwrap_or_else(|| Connection::new(host));
            if let Some(port) = port {
                conn.settings.port = Some(*port);
            }
            Ok((conn, Vec::new()))
        }
        ConnectTarget::RdpFile(path) => {
            let (mut conn, warnings) = import_file(path)?;
            reuse_identity(store, &mut conn);
            Ok((conn, warnings))
        }
        ConnectTarget::RdpFileWithHost { file, host, port } => {
            let (mut conn, warnings) = import_file(file)?;
            conn.host = host.trim().to_owned();
            conn.settings.port = *port;
            reuse_identity(store, &mut conn);
            Ok((conn, warnings))
        }
        ConnectTarget::Saved(name) => store
            .find_exact(name)
            .cloned()
            .map(|conn| (conn, Vec::new()))
            .ok_or_else(|| Failure::bad_input(format!("no saved connection named {name}"))),
        ConnectTarget::SessionId(id) => store
            .get(*id)
            .cloned()
            .map(|conn| (conn, Vec::new()))
            .ok_or_else(|| Failure::bad_input(format!("no saved connection with id {id}"))),
    }
}

/// A short name of the kind of target, for the debug log.
fn target_kind(target: &ConnectTarget) -> &'static str {
    match target {
        ConnectTarget::Host { .. } => "host",
        ConnectTarget::RdpFile(_) => "rdp-file",
        ConnectTarget::RdpFileWithHost { .. } => "rdp-file-with-host",
        ConnectTarget::Saved(_) => "saved-name",
        ConnectTarget::SessionId(_) => "session-id",
    }
}

/// Copies every override that is set on top of `settings`; unset fields keep their value.
pub fn apply_overrides(settings: &mut ConnectionSettings, overrides: &ConnectionSettings) {
    macro_rules! take_set {
        ($($field:ident),* $(,)?) => {
            $(
                if overrides.$field.is_some() {
                    settings.$field = overrides.$field.clone();
                }
            )*
        };
    }
    take_set!(
        port,
        username,
        domain,
        admin_session,
        display,
        color_depth,
        remote_scale_percent,
        smart_sizing,
        clipboard,
        prompt_for_credentials,
        gateway,
        pq_policy,
        redirect_folder,
        audio,
        ssh_port,
        ssh_username,
        legacy_security,
        older_tls,
        keyboard_layout,
    );
}

/// Convenience for the connect path: resolves the target and applies the overrides.
pub fn connection_for(
    store: &Store,
    args: &ConnectArgs,
) -> Result<(Connection, Vec<String>), Failure> {
    let (mut conn, warnings) = resolve_target(store, &args.target)?;
    apply_overrides(&mut conn.settings, &args.overrides);
    tracing::debug!(
        target = target_kind(&args.target),
        host = %conn.host,
        port = ?store.server_port(&conn),
        public = args.public_mode,
        warnings = warnings.len(),
        "connect target resolved"
    );
    Ok((conn, warnings))
}

fn import_file(path: &Path) -> Result<(Connection, Vec<String>), Failure> {
    let file = RdpFile::read(path)
        .map_err(|err| Failure::bad_input(format!("cannot read {}: {err}", path.display())))?;
    let imported = rdpfile::to_connection(&file).map_err(|err| {
        Failure::bad_input(format!("invalid .rdp file {}: {err}", path.display()))
    })?;
    Ok((imported.connection, imported.warnings))
}

/// Gives an imported connection the id and certificate pin of a saved connection with the same
/// host and effective port, so the pin and the recents match across launches of one file.
fn reuse_identity(store: &Store, conn: &mut Connection) {
    let port = store.resolve(conn).port;
    let saved = store.connections().iter().find(|saved| {
        saved.host.trim().eq_ignore_ascii_case(conn.host.trim())
            && store.resolve(saved).port == port
    });
    if let Some(saved) = saved {
        conn.id = saved.id;
        conn.cert_pin = saved.cert_pin.clone();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};
    use ferrolink_core::model::CertPin;
    use ferrolink_core::store::StorePaths;

    const RDP: &str = "full address:s:rdp.example.test:3390\r\nusername:s:alice\r\n";

    #[test]
    fn rdp_file_reuses_saved_identity() {
        let dir = tempfile::tempdir().expect("tempdir");
        let rdp_path = dir.path().join("lab.rdp");
        std::fs::write(&rdp_path, RDP).expect("write rdp");
        let mut store =
            Store::open(StorePaths::in_dir(&dir.path().join("config"))).expect("open store");

        let mut saved = Connection::new("rdp.example.test");
        saved.settings.port = Some(3390);
        saved.cert_pin = Some(CertPin {
            sha256_hex: "ab".repeat(32),
            subject: "CN=rdp.example.test".to_owned(),
            first_seen: Utc
                .with_ymd_and_hms(2026, 1, 2, 3, 4, 5)
                .single()
                .expect("valid time"),
        });
        store
            .upsert_connection(saved.clone())
            .expect("save connection");

        let (conn, _) =
            resolve_target(&store, &ConnectTarget::RdpFile(rdp_path.clone())).expect("resolve");
        assert_eq!(
            conn.id, saved.id,
            "same host and port must reuse the saved id"
        );
        assert_eq!(
            conn.cert_pin, saved.cert_pin,
            "same host and port must reuse the saved pin"
        );

        let mut other_port = Connection::new("rdp.example.test");
        other_port.settings.port = Some(3391);
        other_port.id = uuid::Uuid::new_v4();
        let mut other_store =
            Store::open(StorePaths::in_dir(&dir.path().join("other"))).expect("open store");
        other_store
            .upsert_connection(other_port.clone())
            .expect("save connection");
        let (conn, _) =
            resolve_target(&other_store, &ConnectTarget::RdpFile(rdp_path)).expect("resolve");
        assert_ne!(
            conn.id, other_port.id,
            "a different port must not reuse the id"
        );
        assert!(conn.cert_pin.is_none());
    }

    #[test]
    fn rdp_file_with_host_does_not_take_pin_of_file_host() {
        let dir = tempfile::tempdir().expect("tempdir");
        let rdp_path = dir.path().join("lab.rdp");
        std::fs::write(&rdp_path, RDP).expect("write rdp");
        let mut store =
            Store::open(StorePaths::in_dir(&dir.path().join("config"))).expect("open store");
        let pin = |hex: &str| CertPin {
            sha256_hex: hex.repeat(32),
            subject: "CN=pinned".to_owned(),
            first_seen: Utc
                .with_ymd_and_hms(2026, 1, 2, 3, 4, 5)
                .single()
                .expect("valid time"),
        };

        // Saved entry for the file's own host (rdp.example.test:3390) with a pin.
        let mut file_host = Connection::new("rdp.example.test");
        file_host.settings.port = Some(3390);
        file_host.cert_pin = Some(pin("ab"));
        store
            .upsert_connection(file_host.clone())
            .expect("save file host");

        // Saved entry for the new host (new.example.test:3390) with a different pin.
        let mut new_host = Connection::new("new.example.test");
        new_host.settings.port = Some(3390);
        new_host.cert_pin = Some(pin("cd"));
        store
            .upsert_connection(new_host.clone())
            .expect("save new host");

        // /v: names another host with no saved entry: the file host's id and pin must not attach.
        let other = ConnectTarget::RdpFileWithHost {
            file: rdp_path.clone(),
            host: "other.example.test".to_owned(),
            port: Some(3390),
        };
        let (conn, _) = resolve_target(&store, &other).expect("resolve");
        assert_ne!(
            conn.id, file_host.id,
            "file host id must not be reused for another host"
        );
        assert!(
            conn.cert_pin.is_none(),
            "file host pin must not be attached to another host"
        );
        assert_eq!(conn.host, "other.example.test");

        // /v: names the saved new host and port: its saved identity and pin are used.
        let saved_new = ConnectTarget::RdpFileWithHost {
            file: rdp_path,
            host: "new.example.test".to_owned(),
            port: Some(3390),
        };
        let (conn, _) = resolve_target(&store, &saved_new).expect("resolve");
        assert_eq!(
            conn.id, new_host.id,
            "saved entry for the new host must be used"
        );
        assert_eq!(conn.cert_pin, new_host.cert_pin);
    }

    #[test]
    fn overrides_replace_only_set_fields() {
        let mut settings = ConnectionSettings {
            username: Some("saved".to_owned()),
            port: Some(3389),
            ..ConnectionSettings::default()
        };
        let overrides = ConnectionSettings {
            username: Some("override".to_owned()),
            ..ConnectionSettings::default()
        };
        apply_overrides(&mut settings, &overrides);
        assert_eq!(settings.username.as_deref(), Some("override"));
        assert_eq!(settings.port, Some(3389));
    }
}
