//! Tests of the mRemoteNG import (V-013). Files are written to temporary folders or read from
//! `tests/fixtures/mremoteng`; the expected values follow the mRemoteNG format (see the notes in
//! `src/mremoteng.rs`). Test values only: example.com hosts and made-up passwords.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use aes_gcm::aead::consts::U16;
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::aes::Aes256;
use aes_gcm::{AesGcm, Nonce};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use ferrolink_core::model::{ClipboardMode, ColorDepth, Connection, DisplayMode, Folder};
use ferrolink_import::api::{plan_import, ImportError, ImportPlan, ImportSource};
use ferrolink_secrets::Credentials;
use secrecy::{ExposeSecret, SecretString};

type Gcm = AesGcm<Aes256, U16>;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/mremoteng");
const CUSTOM: &str = "Correct-Horse-9";
const DEFAULT: &str = "mR3m";
/// Iterations used by generated test files (the default of mRemoteNG is 1000).
const ITER: u32 = 1000;
/// Iterations for files with thousands of values, so that debug builds stay fast.
const FAST: u32 = 1;

static COUNTER: AtomicU64 = AtomicU64::new(1);

/// A 16-byte value that is different on every call.
fn fresh16() -> [u8; 16] {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut out = [0x3c; 16];
    out[..8].copy_from_slice(&n.to_le_bytes());
    out
}

/// Encrypts text the way mRemoteNG does: salt, nonce, GCM output; the salt is the associated data.
fn encrypt_text(plain: &[u8], password: &str, iterations: u32) -> String {
    let salt = fresh16();
    let nonce = fresh16();
    let password_bytes: Vec<u8> = password.chars().map(|c| c as u8).collect();
    let mut key = [0u8; 32];
    pbkdf2::pbkdf2_hmac::<sha1::Sha1>(&password_bytes, &salt, iterations, &mut key);
    let cipher = Gcm::new_from_slice(&key).expect("key length");
    let body = cipher
        .encrypt(
            &Nonce::<U16>::from(nonce),
            Payload {
                msg: plain,
                aad: &salt,
            },
        )
        .expect("encrypt");
    let mut raw = Vec::new();
    raw.extend_from_slice(&salt);
    raw.extend_from_slice(&nonce);
    raw.extend_from_slice(&body);
    STANDARD.encode(raw)
}

/// The root element with its attributes, the format version and the file body.
fn file_text_with(
    root: &str,
    version: &str,
    password: &str,
    iterations: u32,
    full: bool,
    body: &str,
) -> String {
    let protected = encrypt_text(b"ThisIsProtected", password, iterations);
    let content = if full {
        encrypt_text(body.as_bytes(), password, iterations)
    } else {
        body.to_string()
    };
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<mrng:Connections xmlns:mrng="http://mremoteng.org" Name="Connections" Export="false" {root} Protected="{protected}" ConfVersion="{version}">
{content}
</mrng:Connections>
"#
    )
}

/// A complete file in the supported format (version 2.6).
fn file_text(password: &str, iterations: u32, full: bool, body: &str) -> String {
    let root = format!(
        r#"EncryptionEngine="AES" BlockCipherMode="GCM" KdfIterations="{iterations}" FullFileEncryption="{full}""#
    );
    file_text_with(&root, "2.6", password, iterations, full, body)
}

/// One node of a file; the fields are what the import reads.
#[derive(Default)]
struct Spec<'a> {
    kind: &'a str,
    name: &'a str,
    host: &'a str,
    protocol: &'a str,
    port: &'a str,
    user: &'a str,
    domain: &'a str,
    password: String,
    /// Inherit flags for username, domain and password.
    inherit: [bool; 3],
    resolution: &'a str,
    colors: &'a str,
    console: bool,
    /// Extra raw attributes, each with a leading space.
    extra: &'a str,
}

/// A connection node with RDP defaults.
fn rdp<'a>(name: &'a str, host: &'a str) -> Spec<'a> {
    Spec {
        kind: "Connection",
        name,
        host,
        protocol: "RDP",
        port: "3389",
        resolution: "FitToWindow",
        colors: "Colors32Bit",
        ..Spec::default()
    }
}

/// A folder node.
fn folder(name: &str) -> Spec<'_> {
    Spec {
        kind: "Container",
        name,
        protocol: "RDP",
        port: "3389",
        resolution: "FitToWindow",
        colors: "Colors32Bit",
        ..Spec::default()
    }
}

/// One `Node` element with its children.
fn node(spec: &Spec<'_>, children: &str) -> String {
    let [user, domain, password] = spec.inherit;
    let attrs = format!(
        r#"Name="{name}" Type="{kind}" Hostname="{host}" Protocol="{protocol}" Port="{port}" Username="{user_name}" Domain="{domain_name}" Password="{password_text}" Resolution="{resolution}" Colors="{colors}" ConnectToConsole="{console}" RDGatewayUsageMethod="Never" RDGatewayHostname="" RDGatewayUseConnectionCredentials="No" InheritUsername="{user}" InheritDomain="{domain}" InheritPassword="{password}" InheritPort="false" InheritResolution="false" InheritColors="false" InheritUseConsoleSession="false" InheritRDGatewayUsageMethod="false" InheritRDGatewayHostname="false" InheritRDGatewayUseConnectionCredentials="false"{extra}"#,
        extra = spec.extra,
        name = spec.name,
        kind = spec.kind,
        host = spec.host,
        protocol = spec.protocol,
        port = spec.port,
        user_name = spec.user,
        domain_name = spec.domain,
        password_text = spec.password,
        resolution = spec.resolution,
        colors = spec.colors,
        console = spec.console,
    );
    if children.is_empty() {
        format!("<Node {attrs} />\n")
    } else {
        format!("<Node {attrs}>\n{children}</Node>\n")
    }
}

/// The sample tree: a folder with two connections, a folder, and skipped entries.
fn sample_body(password: &str) -> String {
    sample_body_with(password, encrypt_text(b"mail-secret", password, ITER))
}

/// The sample tree with the stored value of the Mail password replaced (for tamper tests).
fn sample_body_with(password: &str, mail_value: String) -> String {
    let office_value = encrypt_text(b"office-secret", password, ITER);
    let office = Spec {
        user: "admin",
        domain: "example",
        password: office_value,
        ..folder("Office")
    };
    let web = Spec {
        console: true,
        resolution: "Res1920x1080",
        colors: "Colors24Bit",
        inherit: [true, true, true],
        ..rdp("Web 01", "web01.example.com")
    };
    let mail = Spec {
        port: "3390",
        user: "ops",
        password: mail_value,
        inherit: [false, false, false],
        ..rdp("Mail", "mail.example.com")
    };
    let ssh = Spec {
        protocol: "SSH2",
        port: "22",
        ..rdp("Lab SSH", "ssh.example.com")
    };
    let no_host = rdp("No host", "");
    let top = Spec {
        user: "root",
        inherit: [true, false, true],
        ..rdp("Top RDP", "top.example.com")
    };
    let office_children = format!("{}{}", node(&web, ""), node(&mail, ""));
    [
        node(&office, &office_children),
        node(&folder("Dev/Team"), ""),
        node(&ssh, ""),
        node(&no_host, ""),
        node(&top, ""),
    ]
    .concat()
}

/// Writes the fixture files (run once with `--ignored`; the independent fixture is made outside).
#[test]
#[ignore = "generates the fixture files; run by hand"]
fn generate_fixtures() {
    let dir = Path::new(FIXTURES);
    std::fs::create_dir_all(dir).expect("fixture folder");
    let files = [
        (
            "default_password.xml",
            file_text(DEFAULT, ITER, false, &sample_body(DEFAULT)),
        ),
        (
            "custom_password.xml",
            file_text(CUSTOM, ITER, false, &sample_body(CUSTOM)),
        ),
        (
            "full_file.xml",
            file_text(DEFAULT, ITER, true, &sample_body(DEFAULT)),
        ),
    ];
    for (name, text) in files {
        std::fs::write(dir.join(name), text).expect("write fixture");
    }
}

/// The sample tree plus a connection with the 2.7 clipboard and favourite attributes.
fn version_body() -> String {
    let clip = Spec {
        extra: r#" RedirectClipboard="false" Favorite="true" InheritRedirectClipboard="false" InheritFavorite="false""#,
        ..rdp("Clip", "clip.example.com")
    };
    format!("{}{}", sample_body(DEFAULT), node(&clip, ""))
}

/// A complete file of the given format version with the version body.
fn version_file(version: &str) -> String {
    let root = format!(
        r#"EncryptionEngine="AES" BlockCipherMode="GCM" KdfIterations="{ITER}" FullFileEncryption="false""#
    );
    file_text_with(&root, version, DEFAULT, ITER, false, &version_body())
}

/// Writes the fixtures of formats 2.7, 2.8 and 2.9 (run once with `--ignored`).
#[test]
#[ignore = "generates the version fixture files; run by hand"]
fn generate_version_fixtures() {
    let dir = Path::new(FIXTURES);
    std::fs::create_dir_all(dir).expect("fixture folder");
    for version in ["2.7", "2.8", "2.9"] {
        let name = format!("version_{}.xml", version.replace('.', "_"));
        std::fs::write(dir.join(name), version_file(version)).expect("write fixture");
    }
}

/// Imports a fixture file.
fn import_fixture(name: &str, password: Option<&str>) -> Result<ImportPlan, ImportError> {
    let path: PathBuf = Path::new(FIXTURES).join(name);
    plan_import(&ImportSource::MRemoteNg {
        path,
        password: password.map(|p| SecretString::from(p.to_string())),
    })
}

/// Imports a file written to a temporary folder.
fn import_text(text: &str, password: Option<&str>) -> Result<ImportPlan, ImportError> {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("confCons.xml");
    std::fs::write(&path, text).expect("write file");
    plan_import(&ImportSource::MRemoteNg {
        path,
        password: password.map(|p| SecretString::from(p.to_string())),
    })
}

/// The import plan, or a panic naming the error.
fn expect_plan(result: Result<ImportPlan, ImportError>) -> ImportPlan {
    match result {
        Ok(plan) => plan,
        Err(error) => panic!("import failed: {error}"),
    }
}

/// The connection with a name.
fn connection<'a>(plan: &'a ImportPlan, name: &str) -> &'a Connection {
    plan.connections
        .iter()
        .find(|c| c.name == name)
        .unwrap_or_else(|| panic!("no connection named {name}"))
}

/// The folder with a name.
fn folder_named<'a>(plan: &'a ImportPlan, name: &str) -> &'a Folder {
    plan.folders
        .iter()
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("no folder named {name}"))
}

/// The credentials stored for a connection.
fn credentials_of<'a>(plan: &'a ImportPlan, conn: &Connection) -> Option<&'a Credentials> {
    plan.credentials
        .iter()
        .find(|(id, _)| *id == conn.id)
        .map(|(_, credentials)| credentials)
}

/// Asserts the user name, domain and password of a connection's credentials.
fn assert_credentials(
    plan: &ImportPlan,
    conn: &Connection,
    user: &str,
    domain: Option<&str>,
    pw: &str,
) {
    let credentials = credentials_of(plan, conn).expect("credentials");
    assert_eq!(credentials.username, user);
    assert_eq!(credentials.domain.as_deref(), domain);
    assert_eq!(credentials.password.expose_secret(), pw);
}

/// The warnings of the sample tree, as the import words them.
fn sample_warnings() -> Vec<String> {
    vec![
        "1 SSH, VNC or other connection was skipped. FerroLink opens only Remote Desktop.".into(),
        "1 connection without a host was skipped.".into(),
        "The password of 1 folder was not imported: FerroLink folders have no password store. Connections that inherited it keep the password.".into(),
    ]
}

#[test]
fn imports_tree_and_inheritance() {
    let plan = expect_plan(import_fixture("default_password.xml", None));
    let mut names: Vec<&str> = plan.folders.iter().map(|f| f.name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ["Dev-Team", "Office"]);
    let names: Vec<&str> = plan.connections.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["Web 01", "Mail", "Top RDP"]);
    let office = folder_named(&plan, "Office");
    assert_eq!(office.parent, None);
    assert_eq!(office.settings.username.as_deref(), Some("admin"));
    assert_eq!(connection(&plan, "Web 01").folder, Some(office.id));
    assert_eq!(connection(&plan, "Mail").folder, Some(office.id));
    assert_eq!(connection(&plan, "Top RDP").folder, None);
    let web = connection(&plan, "Web 01");
    assert_eq!(
        web.settings.username, None,
        "inherited user name stays None"
    );
    assert_eq!(web.settings.domain, None, "inherited domain stays None");
    assert_eq!(
        connection(&plan, "Mail").settings.username.as_deref(),
        Some("ops")
    );
    assert_eq!(connection(&plan, "Mail").settings.port, Some(3390));
    assert_eq!(
        connection(&plan, "Top RDP").settings.username.as_deref(),
        Some("root"),
        "an inherit flag at the top level is ignored"
    );
    assert_eq!(plan.warnings, sample_warnings());
}

#[test]
fn decrypts_default_password() {
    let plan = expect_plan(import_fixture("default_password.xml", None));
    assert_credentials(&plan, connection(&plan, "Mail"), "ops", None, "mail-secret");
    assert_credentials(
        &plan,
        connection(&plan, "Web 01"),
        "admin",
        Some("example"),
        "office-secret",
    );
}

#[test]
fn decrypts_custom_password() {
    let plan = expect_plan(import_fixture("custom_password.xml", Some(CUSTOM)));
    assert_credentials(&plan, connection(&plan, "Mail"), "ops", None, "mail-secret");
    assert_credentials(
        &plan,
        connection(&plan, "Web 01"),
        "admin",
        Some("example"),
        "office-secret",
    );
}

#[test]
fn wrong_password_errors() {
    let missing = import_fixture("custom_password.xml", None);
    assert!(matches!(missing, Err(ImportError::WrongPassword)));
    let wrong = import_fixture("custom_password.xml", Some("not-the-password"));
    assert!(matches!(wrong, Err(ImportError::WrongPassword)));
    let default_wrong = import_fixture("default_password.xml", Some(CUSTOM));
    assert!(matches!(default_wrong, Err(ImportError::WrongPassword)));
}

#[test]
fn full_file_encryption() {
    let plan = expect_plan(import_fixture("full_file.xml", None));
    assert_eq!(plan.connections.len(), 3);
    assert_eq!(plan.folders.len(), 2);
    assert_credentials(&plan, connection(&plan, "Mail"), "ops", None, "mail-secret");
    assert_eq!(plan.warnings, sample_warnings());
    let wrong = import_fixture("full_file.xml", Some(CUSTOM));
    assert!(matches!(wrong, Err(ImportError::WrongPassword)));
    let one_off = import_fixture("full_file.xml", Some("mR3n"));
    assert!(matches!(one_off, Err(ImportError::WrongPassword)));
}

#[test]
fn independent_ciphertext_decrypts() {
    let plan = expect_plan(import_fixture("independent.xml", Some("Independent-42")));
    let conn = connection(&plan, "Independent");
    assert_credentials(&plan, conn, "indy", None, "independent-secret");
}

#[test]
fn skips_non_rdp_with_warning() {
    let plan = expect_plan(import_fixture("default_password.xml", None));
    assert!(plan
        .warnings
        .iter()
        .any(|w| w
            == "1 SSH, VNC or other connection was skipped. FerroLink opens only Remote Desktop."));
    let two = format!(
        "{}{}",
        node(
            &Spec {
                protocol: "VNC",
                ..rdp("A", "a.example.com")
            },
            ""
        ),
        node(
            &Spec {
                protocol: "SSH2",
                ..rdp("B", "b.example.com")
            },
            ""
        )
    );
    let plan = expect_plan(import_text(&file_text(DEFAULT, ITER, false, &two), None));
    assert!(plan.connections.is_empty());
    assert!(plan.warnings.contains(
        &"2 SSH, VNC or other connections were skipped. FerroLink opens only Remote Desktop."
            .to_string()
    ));
}

#[test]
fn maps_resolution_and_colors() {
    let cases = [
        (
            "FitToWindow",
            "Colors32Bit",
            DisplayMode::FitWindow,
            ColorDepth::Bpp32,
        ),
        (
            "Fullscreen",
            "Colors15Bit",
            DisplayMode::Fullscreen,
            ColorDepth::Bpp16,
        ),
        (
            "Res1920x1080",
            "Colors24Bit",
            DisplayMode::Fixed {
                width: 1920,
                height: 1080,
            },
            ColorDepth::Bpp32,
        ),
        (
            "Res800x600",
            "Colors16Bit",
            DisplayMode::Fixed {
                width: 800,
                height: 600,
            },
            ColorDepth::Bpp16,
        ),
    ];
    let mut body = String::new();
    for (index, &(resolution, colors, _, _)) in cases.iter().enumerate() {
        let name = format!("Case {index}");
        let host = format!("case{index}.example.com");
        body.push_str(&node(
            &Spec {
                resolution,
                colors,
                ..rdp(&name, &host)
            },
            "",
        ));
    }
    let plan = expect_plan(import_text(&file_text(DEFAULT, ITER, false, &body), None));
    for (index, (_, _, display, depth)) in cases.iter().enumerate() {
        let conn = connection(&plan, &format!("Case {index}"));
        assert_eq!(conn.settings.display, Some(*display));
        assert_eq!(conn.settings.color_depth, Some(*depth));
    }
    let smart = Spec {
        resolution: "SmartSize",
        ..rdp("Smart", "smart.example.com")
    };
    let plan = expect_plan(import_text(
        &file_text(DEFAULT, ITER, false, &node(&smart, "")),
        None,
    ));
    let conn = connection(&plan, "Smart");
    assert_eq!(conn.settings.display, Some(DisplayMode::FitWindow));
    assert_eq!(conn.settings.smart_sizing, Some(true));
    let plain256 = Spec {
        colors: "Colors256",
        ..rdp("Old colours", "old.example.com")
    };
    let plan = expect_plan(import_text(
        &file_text(DEFAULT, ITER, false, &node(&plain256, "")),
        None,
    ));
    assert_eq!(
        connection(&plan, "Old colours").settings.color_depth,
        Some(ColorDepth::Bpp16)
    );
    assert!(plan.warnings.contains(
        &"1 entry uses 256 colors, which FerroLink does not offer; 16 bit is used instead."
            .to_string()
    ));
}

#[test]
fn container_password_goes_to_children() {
    let plan = expect_plan(import_fixture("default_password.xml", None));
    let folder = folder_named(&plan, "Office");
    assert!(folder.settings.username.is_some());
    assert_credentials(
        &plan,
        connection(&plan, "Web 01"),
        "admin",
        Some("example"),
        "office-secret",
    );
    assert!(plan
        .warnings
        .iter()
        .any(|w| w.contains("of 1 folder was not imported")));
}

/// A root element with the given engine, mode and version, and no values.
fn root_with(engine: &str, mode: &str, version: &str) -> String {
    let protected = encrypt_text(b"ThisIsProtected", DEFAULT, ITER);
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<mrng:Connections xmlns:mrng="http://mremoteng.org" Name="Connections" EncryptionEngine="{engine}" BlockCipherMode="{mode}" KdfIterations="{ITER}" FullFileEncryption="false" Protected="{protected}" ConfVersion="{version}">
</mrng:Connections>
"#
    )
}

#[test]
fn unsupported_cipher_is_explained() {
    let cases = [
        root_with("Serpent", "GCM", "2.6"),
        root_with("Twofish", "GCM", "2.6"),
        root_with("AES", "CCM", "2.6"),
        root_with("AES", "EAX", "2.6"),
        root_with("Serpent", "GCM", "2.9"),
        root_with("AES", "EAX", "2.10"),
        root_with("AES", "GCM", "2.5"),
        r#"<?xml version="1.0" encoding="utf-8"?><Connections Name="Connections" ConfVersion="1.9"></Connections>"#.to_string(),
    ];
    for text in cases {
        match import_text(&text, None) {
            Err(ImportError::Format(message)) => {
                assert!(message.contains("AES and GCM"), "message was: {message}");
            }
            other => panic!("expected a format error, got {other:?}"),
        }
    }
}

#[test]
fn tampered_values_do_not_panic() {
    let good = encrypt_text(b"mail-secret", DEFAULT, ITER);
    let raw = STANDARD.decode(&good).expect("base64");
    let cut = good[..good.len() / 2].to_string();
    let mut flipped_bytes = raw.clone();
    let middle = flipped_bytes.len() / 2;
    flipped_bytes[middle] ^= 0x01;
    let flipped = STANDARD.encode(flipped_bytes);
    let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
    let random_bytes: Vec<u8> = (0..raw.len())
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed & 0xff) as u8
        })
        .collect();
    let random = STANDARD.encode(random_bytes);
    for value in [cut, flipped, random, "!!not base64!!".to_string()] {
        let body = sample_body_with(DEFAULT, value);
        let plan = expect_plan(import_text(&file_text(DEFAULT, ITER, false, &body), None));
        assert!(plan
            .warnings
            .iter()
            .any(|w| w.starts_with("1 password could not be decrypted")));
        assert!(connection(&plan, "Mail").settings.username.is_some());
    }
    let short_check = r#"<?xml version="1.0" encoding="utf-8"?><mrng:Connections xmlns:mrng="http://mremoteng.org" Name="Connections" EncryptionEngine="AES" BlockCipherMode="GCM" KdfIterations="1000" FullFileEncryption="false" Protected="AAAA" ConfVersion="2.6"></mrng:Connections>"#;
    assert!(matches!(
        import_text(short_check, None),
        Err(ImportError::Format(_))
    ));
}

#[test]
fn huge_iterations_rejected() {
    for iterations in ["10000001", "0", "-5", "99999999999"] {
        let root = format!(
            r#"EncryptionEngine="AES" BlockCipherMode="GCM" KdfIterations="{iterations}" FullFileEncryption="false""#
        );
        let text = file_text_with(&root, "2.6", DEFAULT, ITER, false, "");
        match import_text(&text, None) {
            Err(ImportError::Format(_)) => {}
            other => panic!("iterations {iterations}: expected a format error, got {other:?}"),
        }
    }
}

#[test]
fn deep_nesting_is_clamped_to_level_32() {
    let nest = |levels: usize| {
        let open: String = (0..levels)
            .map(|level| format!("<Node Name=\"F{level}\" Type=\"Container\" Protocol=\"RDP\">\n"))
            .collect();
        let deep = node(&rdp("Deep", "deep.example.com"), "");
        let close = "</Node>\n".repeat(levels);
        file_text(DEFAULT, FAST, false, &format!("{open}{deep}{close}"))
    };
    let plan = expect_plan(import_text(&nest(32), None));
    assert_eq!(plan.folders.len(), 32);
    assert!(plan.warnings.is_empty(), "warnings: {:?}", plan.warnings);
    let plan = expect_plan(import_text(&nest(33), None));
    assert_eq!(plan.folders.len(), 32);
    assert_eq!(
        connection(&plan, "Deep").folder,
        Some(folder_named(&plan, "F31").id),
        "the deep connection goes to the level 32 folder"
    );
    assert_eq!(
        plan.warnings,
        ["1 folder nested deeper than 32 levels was not created; their connections went to the deepest folder."]
    );
    let plan = expect_plan(import_text(&nest(20_000), None));
    assert_eq!(plan.folders.len(), 32);
    assert!(plan.warnings.contains(
        &"19968 folders nested deeper than 32 levels were not created; their connections went to the deepest folder."
            .to_string()
    ));
}

#[test]
fn byte_order_mark_is_skipped() {
    let mut bytes = vec![0xEF, 0xBB, 0xBF];
    bytes.extend_from_slice(file_text(DEFAULT, ITER, false, &sample_body(DEFAULT)).as_bytes());
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("confCons.xml");
    std::fs::write(&path, bytes).expect("write file");
    let plan = expect_plan(plan_import(&ImportSource::MRemoteNg {
        path,
        password: None,
    }));
    assert_eq!(plan.connections.len(), 3);
}

#[test]
fn file_over_64_mb_is_refused() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("confCons.xml");
    let file = std::fs::File::create(&path).expect("create file");
    file.set_len(64 * 1024 * 1024 + 1).expect("sparse length");
    match plan_import(&ImportSource::MRemoteNg {
        path,
        password: None,
    }) {
        Err(ImportError::Format(message)) => assert!(message.contains("64 MB"), "{message}"),
        other => panic!("expected a format error, got {other:?}"),
    }
}

#[test]
fn node_count_is_limited() {
    let entry = "<Node Name=\"n\" Type=\"Other\" />\n";
    let ok = file_text(DEFAULT, FAST, false, &entry.repeat(100_000));
    let plan = expect_plan(import_text(&ok, None));
    assert!(plan
        .warnings
        .contains(&"100000 entries of an unknown type were skipped.".to_string()));
    let too_many = file_text(DEFAULT, FAST, false, &entry.repeat(100_001));
    assert!(matches!(
        import_text(&too_many, None),
        Err(ImportError::Format(_))
    ));
}

#[test]
fn key_derivation_work_is_limited() {
    let mut body = String::new();
    for index in 0..101 {
        let name = format!("W{index}");
        let spec = Spec {
            password: "AAAA".to_string(),
            ..rdp(&name, "w.example.com")
        };
        body.push_str(&node(&spec, ""));
    }
    let root = r#"EncryptionEngine="AES" BlockCipherMode="GCM" KdfIterations="10000000" FullFileEncryption="false""#;
    let text = file_text_with(root, "2.6", DEFAULT, FAST, false, &body);
    let start = Instant::now();
    match import_text(&text, None) {
        Err(ImportError::Format(message)) => {
            assert!(message.contains("1,000,000,000"), "{message}");
        }
        other => panic!("expected a format error, got {other:?}"),
    }
    assert!(
        start.elapsed().as_secs() < 5,
        "the check must return at once"
    );
}

#[test]
fn newer_version_is_read_with_warning() {
    let plan = expect_plan(import_text(&root_with("AES", "GCM", "2.10"), None));
    assert_eq!(
        plan.warnings,
        ["This file was written by a newer mRemoteNG version. Please check the imported connections."]
    );
    assert!(matches!(
        import_text(&root_with("Serpent", "GCM", "2.10"), None),
        Err(ImportError::Format(_))
    ));
}

#[test]
fn version_fixtures_import_with_clipboard_and_favorite() {
    for name in ["version_2_7.xml", "version_2_8.xml", "version_2_9.xml"] {
        let plan = expect_plan(import_fixture(name, None));
        let clip = connection(&plan, "Clip");
        assert_eq!(clip.settings.clipboard, Some(ClipboardMode::Off), "{name}");
        assert!(clip.favorite, "{name}");
        assert_credentials(&plan, connection(&plan, "Mail"), "ops", None, "mail-secret");
        assert_eq!(plan.warnings, sample_warnings(), "{name}");
    }
}

#[test]
fn clipboard_of_old_files_is_shared() {
    let plan = expect_plan(import_fixture("default_password.xml", None));
    for conn in &plan.connections {
        assert_eq!(
            conn.settings.clipboard,
            Some(ClipboardMode::Text),
            "{}",
            conn.name
        );
        assert!(!conn.favorite, "{}", conn.name);
    }
}

#[test]
fn dpapi_file_imports_without_passwords() {
    let spec = Spec {
        user: "user",
        password: "AAAA".to_string(),
        ..rdp("Dpapi", "dp.example.com")
    };
    let text = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<mrng:Connections xmlns:mrng="http://mremoteng.org" Name="Connections" Export="false" KeyProtection="Dpapi" EncryptionEngine="AES" BlockCipherMode="GCM" KdfIterations="1000" FullFileEncryption="false" ConfVersion="2.9">
{}</mrng:Connections>
"#,
        node(&spec, "")
    );
    let plan = expect_plan(import_text(&text, Some(CUSTOM)));
    assert!(credentials_of(&plan, connection(&plan, "Dpapi")).is_none());
    assert!(plan
        .warnings
        .contains(&"1 password is protected by Windows (DPAPI) and was not imported.".to_string()));
}

#[test]
fn external_provider_connections_import_without_password() {
    let spec = Spec {
        user: "user",
        password: "AAAA".to_string(),
        extra: r#" ExternalCredentialProvider="OnePassword""#,
        ..rdp("Vault", "vault.example.com")
    };
    let plan = expect_plan(import_text(
        &file_text(DEFAULT, ITER, false, &node(&spec, "")),
        None,
    ));
    assert!(credentials_of(&plan, connection(&plan, "Vault")).is_none());
    assert!(plan.warnings.contains(
        &"1 connection gets the user name or password from an external credential provider and was imported without a password."
            .to_string()
    ));
}

#[test]
fn two_thousand_connections_import() {
    let mut body = String::new();
    for index in 0..2000 {
        let name = format!("Server {index}");
        let host = format!("host{index}.example.com");
        let password = encrypt_text(format!("pw-{index}").as_bytes(), DEFAULT, FAST);
        let spec = Spec {
            user: "user",
            password,
            ..rdp(&name, &host)
        };
        body.push_str(&node(&spec, ""));
    }
    let plan = expect_plan(import_text(&file_text(DEFAULT, FAST, false, &body), None));
    assert_eq!(plan.connections.len(), 2000);
    assert_eq!(plan.credentials.len(), 2000);
    let last = connection(&plan, "Server 1999");
    assert_credentials(&plan, last, "user", None, "pw-1999");
}

#[test]
#[ignore = "timing of 2,000 connections with the default 1000 iterations; run in release mode"]
fn measure_two_thousand_default_iterations() {
    let mut body = String::new();
    for index in 0..2000 {
        let name = format!("Server {index}");
        let host = format!("host{index}.example.com");
        let spec = Spec {
            user: "user",
            password: encrypt_text(format!("pw-{index}").as_bytes(), DEFAULT, ITER),
            ..rdp(&name, &host)
        };
        body.push_str(&node(&spec, ""));
    }
    let text = file_text(DEFAULT, ITER, false, &body);
    let start = Instant::now();
    let plan = expect_plan(import_text(&text, None));
    eprintln!("2000 connections imported in {:?}", start.elapsed());
    assert_eq!(plan.credentials.len(), 2000);
}

#[test]
fn errors_and_debug_contain_no_secrets() {
    let body = sample_body(DEFAULT);
    let plan = expect_plan(import_text(&file_text(DEFAULT, ITER, false, &body), None));
    let debug = format!("{plan:?}");
    for secret in ["mail-secret", "office-secret", "mail.example.com", "ops"] {
        assert!(!debug.contains(secret), "plan debug shows {secret}");
    }
    let wrong = import_fixture("custom_password.xml", Some("Wrong-Pass-77"));
    let message = wrong
        .err()
        .map(|e| format!("{e} {e:?}"))
        .unwrap_or_default();
    assert!(!message.contains("Wrong-Pass-77"));
    assert!(!message.contains(CUSTOM));
    let secret_in_text = r#"<?xml version="1.0"?><Connections Name="Connections" ConfVersion="1.0"><Node Name="mail-secret" Type="Container" /></Connections>"#;
    let failure = import_text(secret_in_text, None)
        .err()
        .map(|e| format!("{e} {e:?}"));
    assert!(failure.is_some_and(|text| !text.contains("mail-secret")));
}

#[test]
fn never_sets_legacy_or_pin() {
    let plan = expect_plan(import_fixture("default_password.xml", None));
    for conn in &plan.connections {
        assert!(conn.cert_pin.is_none());
        assert_eq!(conn.settings.legacy_security, None);
        assert_eq!(conn.settings.redirect_folder, None);
    }
    for folder in &plan.folders {
        assert_eq!(folder.settings.legacy_security, None);
        assert_eq!(folder.settings.redirect_folder, None);
    }
}

/// The node's own attributes with RD Gateway "Always" and a host name. Only the first match is
/// changed, which is the node itself: its children come after it.
fn with_gateway(xml: &str) -> String {
    xml.replacen(
        r#"RDGatewayUsageMethod="Never" RDGatewayHostname="""#,
        r#"RDGatewayUsageMethod="Always" RDGatewayHostname="gw.example.com""#,
        1,
    )
}

#[test]
fn gateway_note_counts_active_gateways() {
    // The folder and one connection set a gateway; a connection that inherits it does not count.
    let inherits = node(&rdp("C2", "c2.example.com"), "")
        .replace(
            r#"InheritRDGatewayUsageMethod="false""#,
            r#"InheritRDGatewayUsageMethod="true""#,
        )
        .replace(
            r#"InheritRDGatewayHostname="false""#,
            r#"InheritRDGatewayHostname="true""#,
        );
    let children = format!(
        "{}{}",
        with_gateway(&node(&rdp("C1", "c1.example.com"), "")),
        inherits
    );
    let body = format!(
        "{}{}",
        with_gateway(&node(&folder("F"), &children)),
        node(&rdp("C3", "c3.example.com"), "")
    );
    let plan = expect_plan(import_text(&file_text(DEFAULT, ITER, false, &body), None));
    assert_eq!(
        plan.warnings
            .iter()
            .filter(|w| w.contains("gateway"))
            .collect::<Vec<_>>(),
        vec!["2 gateway settings were kept, but FerroLink does not use RD Gateway yet."]
    );
    // Without any active gateway there is no note.
    let plan = expect_plan(import_text(
        &file_text(
            DEFAULT,
            ITER,
            false,
            &node(&rdp("C4", "c4.example.com"), ""),
        ),
        None,
    ));
    assert!(!plan.warnings.iter().any(|w| w.contains("gateway")));
}
