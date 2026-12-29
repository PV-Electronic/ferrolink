//! Compile check for the core contract types.

use std::collections::BTreeMap;
use std::path::PathBuf;

use chrono::Utc;
use ferrolink_core::model::{
    CertPin, ClipboardMode, ColorDepth, ConnectResult, Connection, ConnectionId,
    ConnectionSettings, DisplayMode, Folder, FolderId, Gateway, PqPolicy, Profile, ProfileId,
    RecentEntry, ResolvedSettings,
};
use ferrolink_core::store::ConnectionsFile;
use uuid::Uuid;

fn settings() -> ConnectionSettings {
    ConnectionSettings {
        port: Some(3390),
        username: Some("admin".into()),
        domain: Some("CORP".into()),
        admin_session: Some(true),
        display: Some(DisplayMode::Fixed {
            width: 1280,
            height: 720,
        }),
        color_depth: Some(ColorDepth::Bpp32),
        remote_scale_percent: Some(125),
        smart_sizing: Some(false),
        clipboard: Some(ClipboardMode::Text),
        prompt_for_credentials: Some(false),
        gateway: Some(Gateway::Direct),
        pq_policy: Some(PqPolicy::Prefer),
        redirect_folder: Some(PathBuf::from("share")),
        audio: Some(false),
        ssh_port: Some(22),
        ssh_username: Some("admin".into()),
        legacy_security: Some(false),
        older_tls: None,
        keyboard_layout: Some(0x0407),
    }
}

fn resolved() -> ResolvedSettings {
    ResolvedSettings {
        port: 3389,
        username: None,
        domain: None,
        admin_session: false,
        display: DisplayMode::FitWindow,
        color_depth: ColorDepth::Bpp32,
        remote_scale_percent: None,
        smart_sizing: false,
        clipboard: ClipboardMode::Text,
        prompt_for_credentials: false,
        gateway: Gateway::Direct,
        pq_policy: PqPolicy::Prefer,
        redirect_folder: None,
        audio: false,
        ssh_port: 22,
        ssh_username: None,
        legacy_security: false,
        older_tls: false,
        keyboard_layout: None,
    }
}

#[test]
fn contracts_compile() {
    let connection_id: ConnectionId = Uuid::new_v4();
    let profile_id: ProfileId = Uuid::new_v4();
    let folder_id: FolderId = Uuid::new_v4();
    let cert_pin = CertPin {
        sha256_hex: "0".repeat(64),
        subject: "CN=srv01".into(),
        first_seen: Utc::now(),
    };
    let profile = Profile {
        id: profile_id,
        name: "Admins".into(),
        settings: settings(),
        notes: String::new(),
    };
    let folder = Folder {
        id: folder_id,
        name: "Datacenter".into(),
        parent: None,
        settings: settings(),
        profile: Some(profile_id),
    };
    let connection = Connection {
        id: connection_id,
        name: "srv01".into(),
        host: "srv01.corp.local".into(),
        favorite: true,
        folder: Some(folder_id),
        profile: Some(profile_id),
        tags: vec!["web".into()],
        settings: settings(),
        cert_pin: Some(cert_pin),
        extra_rdp: BTreeMap::from([("audiomode:i".into(), "0".into())]),
        protocol: ferrolink_core::model::Protocol::Rdp,
        vnc_without_warning: false,
    };
    let recent = RecentEntry {
        connection_id: Some(connection_id),
        host: connection.host.clone(),
        port: resolved().port,
        at: Utc::now(),
        result: ConnectResult::Connected,
    };
    assert_eq!(recent.connection_id, Some(connection.id));

    let file = ConnectionsFile {
        schema_version: 1,
        defaults: Some(settings()),
        profiles: vec![profile],
        folders: vec![folder],
        connections: vec![connection],
    };
    let text = toml::to_string(&file).expect("serialize connections file");
    let back: ConnectionsFile = toml::from_str(&text).expect("parse connections file");
    assert_eq!(back, file);
}
