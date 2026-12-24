//! Unit tests of the RDCMan parser with a fake DPAPI: passwords, profiles and warnings (V-014).

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use secrecy::ExposeSecret;
use zeroize::Zeroizing;

use super::{build, parse};
use crate::api::ImportPlan;
use crate::dpapi::USER_BLOB_HEADER;

/// The fake decryption: the plain text follows the DPAPI header unchanged.
fn fake(blob: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    blob.get(USER_BLOB_HEADER.len()..)
        .map(|rest| Zeroizing::new(rest.to_vec()))
}

/// Base64 text of a blob with the user-account header and the given plain bytes.
fn blob_bytes(plain: &[u8]) -> String {
    let mut bytes = USER_BLOB_HEADER.to_vec();
    bytes.extend_from_slice(plain);
    STANDARD.encode(bytes)
}

/// Base64 text of a password: a user-account blob whose plain text is UTF-16 little endian.
fn blob(password: &str) -> String {
    blob_bytes(&utf16(password))
}

/// UTF-16 little endian bytes of a text.
fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// A whole file with the given XML inside the file element.
fn file(body: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<RDCMan programVersion=\"2.7\" schemaVersion=\"3\">\n<file>\n<properties><name>Lab</name></properties>\n{body}\n</file>\n</RDCMan>\n"
    )
}

/// The plan of inline XML, read with the fake decryption.
fn plan_of(text: &str, on_windows: bool) -> ImportPlan {
    let parsed = parse(text, &fake).expect("the test file reads");
    build(parsed, on_windows)
}

/// The Windows sentence for passwords that could not be read, without the count.
const UNREADABLE_WINDOWS: &str = "passwords could not be read, because the file protects them with a certificate or another Windows user account.";

#[test]
fn profile_shared_by_two_servers_is_one_profile() {
    let text = file(&format!(
        r#"<credentialsProfiles><credentialsProfile><profileName>Admins</profileName><userName>admin</userName><domain>CORP</domain><password>{}</password></credentialsProfile></credentialsProfiles>
        <group><properties><name>Web</name></properties>
          <server><properties><name>a.example.com</name></properties><logonCredentials inherit="None"><profileName>Admins</profileName><userName /></logonCredentials></server>
          <server><properties><name>b.example.com</name></properties><logonCredentials inherit="None"><profileName>Admins</profileName><userName /></logonCredentials></server>
        </group>"#,
        blob("pw-admin")
    ));
    let plan = plan_of(&text, false);
    assert_eq!(plan.profiles.len(), 1, "one profile for two servers");
    let profile = &plan.profiles[0];
    assert_eq!(profile.name, "Admins");
    assert_eq!(profile.settings.username.as_deref(), Some("admin"));
    assert_eq!(profile.settings.domain.as_deref(), Some("CORP"));
    assert_eq!(plan.connections.len(), 2);
    for conn in &plan.connections {
        assert_eq!(conn.profile, Some(profile.id));
        assert_eq!(conn.settings.username, None);
        assert_eq!(conn.settings.domain, None);
    }
    assert_eq!(plan.profile_passwords.len(), 1);
    assert_eq!(plan.profile_passwords[0].0, profile.id);
    assert_eq!(
        plan.profile_passwords[0].1.password.expose_secret(),
        "pw-admin"
    );
    assert!(plan.warnings.is_empty(), "{:?}", plan.warnings);
}

#[test]
fn unreferenced_profile_is_not_created() {
    let text = file(&format!(
        r#"<credentialsProfiles><credentialsProfile><profileName>Other</profileName><userName>o</userName><password>{}</password></credentialsProfile></credentialsProfiles>
        <group><properties><name>Web</name></properties><server><properties><name>x.example.com</name></properties></server></group>"#,
        blob("unused")
    ));
    let plan = plan_of(&text, false);
    assert!(plan.profiles.is_empty());
    assert!(plan.profile_passwords.is_empty());
    assert!(plan.warnings.contains(
        &"1 password was not imported, because Windows protects it for one user account."
            .to_owned()
    ));
}

#[test]
fn group_custom_login_becomes_profile_named_after_group() {
    let text = file(&format!(
        r#"<group><properties><name>Web</name></properties>
        <logonCredentials inherit="None"><userName>gu</userName><domain>D</domain><password>{}</password></logonCredentials>
        <server><properties><name>x.example.com</name></properties></server></group>"#,
        blob("gp")
    ));
    let plan = plan_of(&text, true);
    let web = plan
        .folders
        .iter()
        .find(|f| f.name == "Web")
        .expect("group");
    let profile_id = web.profile.expect("group uses a profile");
    assert_eq!(web.settings.username, None);
    assert_eq!(web.settings.domain, None);
    let profile = plan
        .profiles
        .iter()
        .find(|p| p.id == profile_id)
        .expect("profile");
    assert_eq!(profile.name, "Web");
    assert_eq!(profile.settings.username.as_deref(), Some("gu"));
    assert_eq!(profile.settings.domain.as_deref(), Some("D"));
    assert_eq!(plan.profile_passwords.len(), 1);
    assert_eq!(plan.profile_passwords[0].1.password.expose_secret(), "gp");
}

#[test]
fn group_without_readable_password_keeps_its_login() {
    let text = file(
        r#"<group><properties><name>Web</name></properties>
        <logonCredentials inherit="None"><userName>gu</userName><domain>D</domain></logonCredentials>
        <server><properties><name>x.example.com</name></properties></server></group>"#,
    );
    let plan = plan_of(&text, true);
    let web = plan
        .folders
        .iter()
        .find(|f| f.name == "Web")
        .expect("group");
    assert_eq!(web.profile, None);
    assert_eq!(web.settings.username.as_deref(), Some("gu"));
    assert_eq!(web.settings.domain.as_deref(), Some("D"));
    assert!(plan.profiles.is_empty());
}

#[test]
fn own_server_password_goes_to_the_connection() {
    let text = file(&format!(
        r#"<group><properties><name>Web</name></properties>
        <server><properties><name>x.example.com</name></properties>
        <logonCredentials inherit="None"><userName>su</userName><password>{}</password></logonCredentials></server></group>"#,
        blob("sp")
    ));
    let plan = plan_of(&text, true);
    assert_eq!(plan.credentials.len(), 1);
    let (id, creds) = &plan.credentials[0];
    assert_eq!(*id, plan.connections[0].id);
    assert_eq!(creds.username, "su");
    assert_eq!(creds.password.expose_secret(), "sp");
    assert!(plan.warnings.is_empty(), "{:?}", plan.warnings);
}

#[test]
fn gateway_password_is_ignored_and_counted() {
    let text = file(&format!(
        r#"<group><properties><name>Web</name></properties>
        <server><properties><name>x.example.com</name></properties>
        <gatewaySettings inherit="None"><hostName>gw.example.com</hostName><gatewayPassword>{}</gatewayPassword></gatewaySettings></server></group>"#,
        blob("gw")
    ));
    let plan = plan_of(&text, true);
    assert!(plan.credentials.is_empty());
    assert!(plan.profile_passwords.is_empty());
    assert_eq!(
        plan.warnings,
        vec![
            "1 gateway or unused password was not imported.".to_owned(),
            "1 gateway setting was kept, but FerroLink does not use RD Gateway yet.".to_owned(),
        ],
        "a gateway password is not unreadable, so no unreadable sentence"
    );
}

#[test]
fn unreferenced_readable_profile_password_on_windows_is_gateway_or_unused() {
    let text = file(&format!(
        r#"<credentialsProfiles><credentialsProfile><profileName>Other</profileName><userName>o</userName><password>{}</password></credentialsProfile></credentialsProfiles>
        <group><properties><name>Web</name></properties><server><properties><name>x.example.com</name></properties></server></group>"#,
        blob("unused")
    ));
    let plan = plan_of(&text, true);
    assert!(plan.profiles.is_empty());
    assert_eq!(
        plan.warnings,
        vec!["1 gateway or unused password was not imported.".to_owned()]
    );
}

#[test]
fn unreadable_and_gateway_passwords_get_their_own_windows_sentences() {
    let text = file(&format!(
        r#"<group><properties><name>Web</name></properties>
        <server><properties><name>x.example.com</name></properties>
        <logonCredentials inherit="None"><userName>su</userName><password>{}</password></logonCredentials>
        <gatewaySettings inherit="None"><hostName>gw.example.com</hostName><gatewayPassword>{}</gatewayPassword></gatewaySettings></server>
        <server><properties><name>y.example.com</name></properties>
        <gatewaySettings inherit="None"><hostName>gw.example.com</hostName><gatewayPassword>{}</gatewayPassword></gatewaySettings></server></group>"#,
        STANDARD.encode(b"plain"),
        blob("gw1"),
        blob("gw2")
    ));
    let plan = plan_of(&text, true);
    assert_eq!(
        plan.warnings,
        vec![
            "1 password could not be read, because the file protects it with a certificate or another Windows user account.".to_owned(),
            "2 gateway or unused passwords were not imported.".to_owned(),
            "2 gateway settings were kept, but FerroLink does not use RD Gateway yet.".to_owned(),
        ]
    );
}

#[test]
fn non_dpapi_bytes_are_unreadable() {
    let text = file(&format!(
        r#"<group><properties><name>Web</name></properties>
        <server><properties><name>x.example.com</name></properties>
        <logonCredentials inherit="None"><userName>su</userName><password>{}</password></logonCredentials></server></group>"#,
        STANDARD.encode(b"not a dpapi blob, only text")
    ));
    let plan = plan_of(&text, false);
    assert!(plan.credentials.is_empty());
    assert!(plan.warnings.contains(
        &"1 password was not imported, because Windows protects it for one user account."
            .to_owned()
    ));
}

#[test]
fn utf16_trailing_nul_is_trimmed() {
    let text = file(&format!(
        r#"<group><properties><name>Web</name></properties>
        <server><properties><name>x.example.com</name></properties>
        <logonCredentials inherit="None"><userName>su</userName><password>{}</password></logonCredentials></server></group>"#,
        blob_bytes(&utf16("pw\0\0"))
    ));
    let plan = plan_of(&text, true);
    assert_eq!(plan.credentials.len(), 1);
    assert_eq!(plan.credentials[0].1.password.expose_secret(), "pw");
}

#[test]
fn empty_password_is_no_password() {
    let text = file(&format!(
        r#"<group><properties><name>Web</name></properties>
        <server><properties><name>x.example.com</name></properties>
        <logonCredentials inherit="None"><userName>su</userName><password>{}</password></logonCredentials></server></group>"#,
        blob_bytes(&utf16("\0"))
    ));
    let plan = plan_of(&text, true);
    assert!(plan.credentials.is_empty());
    assert!(plan.warnings.is_empty(), "{:?}", plan.warnings);
}

#[test]
fn broken_passwords_are_unreadable_and_never_panic() {
    let bad = [
        STANDARD.encode(USER_BLOB_HEADER),
        blob_bytes(&[0x41]),
        blob_bytes(&[0x00, 0xD8]),
        "!!! not base64".to_owned(),
    ];
    let servers: String = bad
        .iter()
        .enumerate()
        .map(|(i, text)| {
            format!(
                r#"<server><properties><name>h{i}.example.com</name></properties>
                <logonCredentials inherit="None"><userName>u</userName><password>{text}</password></logonCredentials></server>"#
            )
        })
        .collect();
    let text = file(&format!(
        "<group><properties><name>Web</name></properties>{servers}</group>"
    ));
    let plan = plan_of(&text, true);
    assert!(plan.credentials.is_empty());
    let expected = format!("4 {UNREADABLE_WINDOWS}");
    assert!(plan.warnings.contains(&expected), "{:?}", plan.warnings);
}

#[test]
fn one_unreadable_password_uses_the_singular_on_windows() {
    let text = file(&format!(
        r#"<group><properties><name>Web</name></properties>
        <server><properties><name>x.example.com</name></properties>
        <logonCredentials inherit="None"><userName>su</userName><password>{}</password></logonCredentials></server></group>"#,
        STANDARD.encode(b"plain")
    ));
    let plan = plan_of(&text, true);
    assert!(plan.warnings.contains(
        &"1 password could not be read, because the file protects it with a certificate or another Windows user account."
            .to_owned()
    ));
}

#[test]
fn password_text_is_not_kept_in_fields() {
    let secret_text = blob("never-in-fields");
    let text = file(&format!(
        r#"<group><properties><name>Web</name></properties>
        <server><properties><name>x.example.com</name></properties>
        <logonCredentials inherit="None"><userName>su</userName><password>{secret_text}</password></logonCredentials></server></group>"#
    ));
    let parsed = parse(&text, &fake).expect("reads");
    assert!(parsed.nodes.iter().all(|n| n
        .fields
        .values()
        .all(|v| *v != secret_text && !v.contains("never-in-fields"))));
}

#[test]
fn profile_without_user_name_keeps_the_domain_only() {
    let text = file(&format!(
        r#"<credentialsProfiles><credentialsProfile><profileName>Dom</profileName><domain>D</domain><password>{}</password></credentialsProfile></credentialsProfiles>
        <group><properties><name>Web</name></properties>
        <server><properties><name>x.example.com</name></properties>
        <logonCredentials inherit="None"><profileName>Dom</profileName><userName /></logonCredentials></server></group>"#,
        blob("nope")
    ));
    let plan = plan_of(&text, false);
    assert!(plan.profiles.is_empty());
    assert!(plan.profile_passwords.is_empty());
    let conn = &plan.connections[0];
    assert_eq!(conn.profile, None);
    assert_eq!(conn.settings.username, None);
    assert_eq!(conn.settings.domain.as_deref(), Some("D"));
}
