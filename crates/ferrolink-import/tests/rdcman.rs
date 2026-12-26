//! RDCMan `.rdg` import (V-014).

use std::fs;
use std::path::{Path, PathBuf};

use ferrolink_import::api::{plan_import, ImportError, ImportPlan, ImportSource};

/// Writes `text` to `name` in `dir` and returns the path.
fn write(dir: &Path, name: &str, text: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, text).expect("write fixture");
    path
}

/// Plan of an inline `.rdg` text.
fn plan_of(text: &str) -> Result<ImportPlan, ImportError> {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = write(dir.path(), "test.rdg", text);
    plan_import(&ImportSource::RdcMan { path })
}

/// A minimal file with one group and one server inside it, plus the extra XML given.
fn file_with(group_extra: &str, server_extra: &str) -> String {
    file_with_file_extra("", group_extra, server_extra)
}

/// Like `file_with`, with XML that goes directly into the file element as well.
fn file_with_file_extra(file_extra: &str, group_extra: &str, server_extra: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<RDCMan programVersion="2.7" schemaVersion="3">
  <file>
    <properties><name>Lab</name></properties>
    {file_extra}
    <group>
      <properties><name>Web</name></properties>
      {group_extra}
      <server>
        <properties>
          <displayName>web one</displayName>
          <name>web1.example.com</name>
        </properties>
        {server_extra}
      </server>
    </group>
  </file>
</RDCMan>
"#
    )
}

#[test]
fn rdg_groups_become_folders() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/rdcman/sample.rdg");
    let plan = plan_import(&ImportSource::RdcMan { path }).expect("sample reads");
    assert_eq!(plan.folders.len(), 2, "file folder and group folder");
    let lab = plan
        .folders
        .iter()
        .find(|f| f.name == "Lab")
        .expect("file folder");
    assert!(lab.parent.is_none());
    let web = plan
        .folders
        .iter()
        .find(|f| f.name == "Web-Front")
        .expect("group name with / turned into -");
    assert_eq!(web.parent, Some(lab.id));
    assert_eq!(plan.connections.len(), 1);
    let server = &plan.connections[0];
    assert_eq!(server.host, "web1.example.com");
    assert_eq!(server.name, "web one");
    assert_eq!(server.folder, Some(web.id));
    assert_eq!(server.settings.port, Some(3390), "port taken from the name");
    assert!(plan.credentials.is_empty());
}

#[test]
fn rdg_inherit_from_parent_is_none() {
    let text = file_with(
        r#"<logonCredentials inherit="None"><userName>group-user</userName></logonCredentials>"#,
        r#"<logonCredentials inherit="FromParent"><userName>server-user</userName><domain>CORP</domain></logonCredentials>
        <remoteDesktop inherit="FromParent"><fullScreen>True</fullScreen></remoteDesktop>
        <connectionSettings inherit="FromParent"><port>4000</port></connectionSettings>"#,
    );
    let plan = plan_of(&text).expect("reads");
    let server = &plan.connections[0];
    assert_eq!(server.settings.username, None);
    assert_eq!(server.settings.domain, None);
    assert_eq!(server.settings.display, None);
    assert_eq!(server.settings.port, None);
    let web = plan
        .folders
        .iter()
        .find(|f| f.name == "Web")
        .expect("group");
    assert_eq!(web.settings.username.as_deref(), Some("group-user"));
}

#[test]
fn rdg_group_settings_go_to_the_folder() {
    let text = file_with(
        r#"<connectionSettings inherit="None"><port>3390</port><connectToConsole>True</connectToConsole></connectionSettings>
        <remoteDesktop inherit="None"><sameSizeAsClientArea>False</sameSizeAsClientArea><fullScreen>False</fullScreen><size>1024 x 768</size><colorDepth>16</colorDepth></remoteDesktop>"#,
        r#"<connectionSettings inherit="None"><connectToConsole>False</connectToConsole></connectionSettings>"#,
    );
    let plan = plan_of(&text).expect("reads");
    let web = plan
        .folders
        .iter()
        .find(|f| f.name == "Web")
        .expect("group");
    assert_eq!(web.settings.port, Some(3390));
    assert_eq!(web.settings.admin_session, Some(true));
    assert_eq!(
        web.settings.display,
        Some(ferrolink_core::model::DisplayMode::Fixed {
            width: 1024,
            height: 768
        })
    );
    assert_eq!(
        web.settings.color_depth,
        Some(ferrolink_core::model::ColorDepth::Bpp16)
    );
    let server = &plan.connections[0];
    assert_eq!(
        server.settings.port, None,
        "the server does not repeat the group's port"
    );
    assert_eq!(server.settings.admin_session, Some(false));
    assert!(server.settings.legacy_security.is_none());
    assert!(plan
        .folders
        .iter()
        .all(|f| f.settings.legacy_security.is_none()));
}

#[test]
fn rdg_password_warning() {
    let text = file_with_file_extra(
        r#"<credentialsProfiles><credentialsProfile><profileName>Other</profileName><password>PLACEHOLDER-3</password></credentialsProfile></credentialsProfiles>"#,
        "",
        r#"<logonCredentials inherit="None"><userName>alice</userName><password>PLACEHOLDER-1</password></logonCredentials>
        <gatewaySettings inherit="None"><hostName>gw.example.com</hostName><gatewayPassword>PLACEHOLDER-2</gatewayPassword></gatewaySettings>"#,
    );
    let plan = plan_of(&text).expect("reads");
    // None of the placeholders is a DPAPI blob. On Windows the two logon passwords and the
    // gateway password get a sentence each; elsewhere one sentence covers all three.
    let expected: &[&str] = if cfg!(windows) {
        &[
            "2 passwords could not be read, because the file protects them with a certificate or another Windows user account.",
            "1 gateway or unused password was not imported.",
        ]
    } else {
        &["3 passwords were not imported, because Windows protects them for one user account."]
    };
    let about_passwords: Vec<&str> = plan
        .warnings
        .iter()
        .map(String::as_str)
        .filter(|w| w.contains("password"))
        .collect();
    assert_eq!(about_passwords, expected);
    assert_eq!(
        plan.connections[0].settings.username.as_deref(),
        Some("alice")
    );
}

#[test]
fn rdg_utf16_file() {
    let text = file_with("", "");
    let mut bytes = vec![0xFF, 0xFE];
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("utf16.rdg");
    fs::write(&path, bytes).expect("write");
    let plan = plan_import(&ImportSource::RdcMan { path }).expect("reads utf-16");
    assert_eq!(plan.connections.len(), 1);
    assert_eq!(plan.connections[0].host, "web1.example.com");
}

#[test]
fn rdg_deep_nesting_and_garbage_do_not_panic() {
    // 40 nested groups: only 32 levels are created, the rest go into the deepest folder.
    let mut text = String::from(
        "<?xml version=\"1.0\"?>\n<RDCMan programVersion=\"2.7\" schemaVersion=\"3\"><file><properties><name>Deep</name></properties>",
    );
    for i in 0..40 {
        text.push_str(&format!(
            "<group><properties><name>g{i}</name></properties>"
        ));
    }
    text.push_str("<server><properties><name>deep.example.com</name></properties></server>");
    for _ in 0..40 {
        text.push_str("</group>");
    }
    text.push_str("</file></RDCMan>");
    let plan = plan_of(&text).expect("deep file reads");
    assert_eq!(plan.folders.len(), 32);
    assert_eq!(plan.connections.len(), 1);
    assert!(plan
        .warnings
        .iter()
        .any(|w| w.contains("nested deeper than 32 levels")));

    // Garbage, a DTD and a wrong root never panic.
    assert!(plan_of("\u{0}\u{1}\u{2} not xml <<<").is_err());
    assert!(plan_of("<!DOCTYPE RDCMan [<!ENTITY x SYSTEM \"file:///etc/passwd\">]><RDCMan schemaVersion=\"3\"/>").is_err());
    assert!(plan_of("<Other/>").is_err());
    assert!(plan_of("<RDCMan schemaVersion=\"9\"></RDCMan>").is_err());
    assert!(plan_of("<RDCMan schemaVersion=\"3\"><file><group></file></RDCMan>").is_err());
}

#[test]
fn rdg_disabled_gateway_overrides_the_folder() {
    let text = file_with(
        r#"<gatewaySettings inherit="None"><enabled>True</enabled><hostName>gw.example.com</hostName></gatewaySettings>"#,
        r#"<gatewaySettings inherit="None"><enabled>False</enabled><hostName>gw.example.com</hostName></gatewaySettings>"#,
    );
    let plan = plan_of(&text).expect("reads");
    let web = plan
        .folders
        .iter()
        .find(|f| f.name == "Web")
        .expect("group");
    assert!(matches!(
        web.settings.gateway,
        Some(ferrolink_core::model::Gateway::RdGateway { .. })
    ));
    assert_eq!(
        plan.connections[0].settings.gateway,
        Some(ferrolink_core::model::Gateway::Direct),
        "a switched-off gateway overrides the folder's"
    );
    assert!(plan.warnings.contains(
        &"1 gateway setting was kept, but FerroLink does not use RD Gateway yet.".to_owned()
    ));
}

#[test]
fn rdg_gateway_shares_credentials() {
    let shared = file_with(
        "",
        r#"<gatewaySettings inherit="None"><enabled>True</enabled><hostName>gw.example.com:4443</hostName><credSharing>True</credSharing></gatewaySettings>"#,
    );
    let plan = plan_of(&shared).expect("reads");
    assert_eq!(
        plan.connections[0].settings.gateway,
        Some(ferrolink_core::model::Gateway::RdGateway {
            host: "gw.example.com".to_owned(),
            port: 4443,
            use_target_credentials: true,
        })
    );
    let separate = file_with(
        "",
        r#"<gatewaySettings inherit="None"><enabled>True</enabled><hostName>gw.example.com</hostName><credSharing>False</credSharing></gatewaySettings>"#,
    );
    let plan = plan_of(&separate).expect("reads");
    assert!(matches!(
        plan.connections[0].settings.gateway,
        Some(ferrolink_core::model::Gateway::RdGateway {
            use_target_credentials: false,
            port: 443,
            ..
        })
    ));
}

#[test]
fn rdg_old_schema_is_explained() {
    let old = plan_of("<RDCMan programVersion=\"2.2\" schemaVersion=\"1\"><file/></RDCMan>");
    match old {
        Err(ImportError::Format(message)) => assert_eq!(
            message,
            "This file was saved by an older version of Remote Desktop Connection Manager. Open it in version 2.7 or later, save it, and import it again."
        ),
        other => panic!("expected a format error, got {other:?}"),
    }
    let newer = plan_of("<RDCMan schemaVersion=\"4\"><file/></RDCMan>");
    match newer {
        Err(ImportError::Format(message)) => assert!(message.contains("does not support yet")),
        other => panic!("expected a format error, got {other:?}"),
    }
}

#[test]
fn rdg_warnings_singular() {
    let text = r#"<?xml version="1.0"?>
<RDCMan programVersion="2.7" schemaVersion="3">
  <file>
    <properties><name>Lab</name></properties>
    <server>
      <properties><displayName>nameless</displayName><name></name></properties>
    </server>
    <server>
      <properties><name>one.example.com</name></properties>
      <logonCredentials inherit="None"><userName>bob</userName><password>PLACEHOLDER</password></logonCredentials>
      <gatewaySettings inherit="None"><enabled>True</enabled><hostName>gw.example.com</hostName></gatewaySettings>
    </server>
  </file>
</RDCMan>"#;
    let plan = plan_of(text).expect("reads");
    assert_eq!(plan.connections.len(), 1);
    assert!(plan
        .warnings
        .contains(&"1 server without a host name was skipped.".to_owned()));
    let password = if cfg!(windows) {
        "1 password could not be read, because the file protects it with a certificate or another Windows user account."
    } else {
        "1 password was not imported, because Windows protects it for one user account."
    };
    assert!(plan.warnings.contains(&password.to_owned()));
    assert!(plan.warnings.contains(
        &"1 gateway setting was kept, but FerroLink does not use RD Gateway yet.".to_owned()
    ));
}
