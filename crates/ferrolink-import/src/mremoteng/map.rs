//! Owned by V-013: maps mRemoteNG nodes to folders, connections and credentials.
//!
//! Inheritance follows mRemoteNG: an `Inherit*="true"` attribute means the value comes from
//! the enclosing folder, so the field stays `None`. Top-level nodes have nothing to inherit
//! from; mRemoteNG clears their inherit flags on load, so their own values are used.

use ferrolink_core::model::{
    ClipboardMode, ColorDepth, Connection, ConnectionSettings, DisplayMode, Folder, FolderId,
    Gateway,
};
use ferrolink_secrets::Credentials;
use secrecy::{ExposeSecret, SecretString};
use uuid::Uuid;

use super::crypto::{to_secret, Cipher};
use super::xml::{NodeKind, Parsed, RawNode};
use crate::api::{ImportError, ImportPlan};

/// Deepest folder level that FerroLink stores (the store refuses deeper folders).
const MAX_FOLDER_LEVELS: usize = 32;
/// RD Gateway port when the host text names none.
const DEFAULT_GATEWAY_PORT: u16 = 443;

/// Values that the nodes below a node see (own or inherited).
#[derive(Default)]
struct Effective {
    username: Option<String>,
    domain: Option<String>,
    password: Option<SecretString>,
    /// The user name or password comes from an external credential provider.
    external: bool,
}

/// Things that were skipped or changed, counted for the warnings.
#[derive(Default)]
struct Counts {
    non_rdp: usize,
    no_host: usize,
    unknown: usize,
    undecryptable: usize,
    dpapi: usize,
    external: usize,
    no_user: usize,
    folder_passwords: usize,
    colors_256: usize,
    too_deep: usize,
    gateways: usize,
}

/// Builds the import plan from the parsed nodes. `cipher` is `None` for DPAPI files.
pub(super) fn build(
    parsed: &Parsed,
    cipher: Option<&Cipher>,
    pre_clipboard: bool,
) -> Result<ImportPlan, ImportError> {
    let nodes = &parsed.nodes;
    let mut counts = Counts::default();
    let reachable = reachable_nodes(nodes, &mut counts);
    let depths = folder_depths(nodes, &reachable);
    let mut own_passwords = decrypt_passwords(nodes, &reachable, cipher);
    let mut plan = ImportPlan::default();
    let mut eff: Vec<Effective> = nodes.iter().map(|_| Effective::default()).collect();
    let mut folder_ids: Vec<Option<FolderId>> = vec![None; nodes.len()];
    for (index, node) in nodes.iter().enumerate() {
        if !reachable[index] {
            continue;
        }
        let parent = node.parent;
        let parent_eff = parent.map(|p| copy_effective(&eff[p])).unwrap_or_default();
        let inherits = |key: &str| parent.is_some() && flag(node, key);
        let own_password = own_passwords[index].take();
        let decrypted = own_password.is_some();
        let password_inherited = inherits("InheritPassword");
        let here = effective_of(node, &parent_eff, own_password, &inherits);
        // A stored password that is in effect but does not decrypt.
        let failed = !password_inherited
            && !here.external
            && non_empty(node, "Password").is_some()
            && !decrypted;
        match node.kind {
            NodeKind::Container => {
                if depths[index] > MAX_FOLDER_LEVELS {
                    counts.too_deep += 1;
                    folder_ids[index] = folder_of(&folder_ids, parent);
                } else {
                    let folder = folder_for(
                        node,
                        folder_of(&folder_ids, parent),
                        &inherits,
                        pre_clipboard,
                        &mut counts,
                    );
                    folder_ids[index] = Some(folder.id);
                    plan.folders.push(folder);
                    if !password_inherited && here.password.is_some() {
                        counts.folder_passwords += 1;
                    }
                    count_failure(&mut counts, cipher, failed);
                }
            }
            NodeKind::Connection => {
                if let Some(connection) = connection_for(
                    node,
                    folder_of(&folder_ids, parent),
                    &inherits,
                    pre_clipboard,
                    &mut counts,
                ) {
                    count_failure(&mut counts, cipher, failed);
                    push_credentials(&mut plan, &connection, &here, &mut counts);
                    plan.connections.push(connection);
                }
            }
            NodeKind::Other => {}
        }
        eff[index] = here;
    }
    plan.warnings = warnings(&counts);
    Ok(plan)
}

/// Counts a stored password that could not be used: undecryptable, or DPAPI when no key is used.
fn count_failure(counts: &mut Counts, cipher: Option<&Cipher>, failed: bool) {
    if !failed {
        return;
    }
    if cipher.is_some() {
        counts.undecryptable += 1;
    } else {
        counts.dpapi += 1;
    }
}

/// Nodes that the import looks at: top-level nodes and nodes inside reachable folders.
fn reachable_nodes(nodes: &[RawNode], counts: &mut Counts) -> Vec<bool> {
    let mut reachable = vec![false; nodes.len()];
    for (index, node) in nodes.iter().enumerate() {
        let ok = match node.parent {
            None => true,
            Some(parent) => reachable[parent] && nodes[parent].kind == NodeKind::Container,
        };
        reachable[index] = ok;
        if ok && node.kind == NodeKind::Other {
            counts.unknown += 1;
        }
    }
    reachable
}

/// Folder depth of every reachable folder (top level is 1); 0 for other nodes. Folders deeper
/// than the store allows are not created; their contents go to the deepest allowed folder.
fn folder_depths(nodes: &[RawNode], reachable: &[bool]) -> Vec<usize> {
    let mut depths = vec![0usize; nodes.len()];
    for (index, node) in nodes.iter().enumerate() {
        if !reachable[index] || node.kind != NodeKind::Container {
            continue;
        }
        depths[index] = node.parent.map_or(0, |p| depths[p]) + 1;
    }
    depths
}

/// Decrypts the passwords of the reachable nodes that carry one; failures are `None`. Without
/// a cipher (DPAPI files) nothing is decrypted.
fn decrypt_passwords(
    nodes: &[RawNode],
    reachable: &[bool],
    cipher: Option<&Cipher>,
) -> Vec<Option<SecretString>> {
    let mut result: Vec<Option<SecretString>> = nodes.iter().map(|_| None).collect();
    let Some(cipher) = cipher else {
        return result;
    };
    let mut indexes = Vec::new();
    let mut values = Vec::new();
    for (index, node) in nodes.iter().enumerate() {
        let wanted = reachable[index]
            && (node.kind == NodeKind::Container
                || (node.kind == NodeKind::Connection && is_rdp(node)));
        if let (true, Some(value)) = (wanted, non_empty(node, "Password")) {
            indexes.push(index);
            values.push(value);
        }
    }
    let opened = cipher.open_all(&values);
    for (index, plain) in indexes.into_iter().zip(opened) {
        result[index] = plain.and_then(|bytes| to_secret(&bytes));
    }
    result
}

/// The folder id of the parent, when the parent is a folder.
fn folder_of(folder_ids: &[Option<FolderId>], parent: Option<usize>) -> Option<FolderId> {
    parent.and_then(|p| folder_ids[p])
}

/// Builds the folder for a container node; a '/' in the name becomes '-'.
fn folder_for(
    node: &RawNode,
    parent: Option<FolderId>,
    inherits: &dyn Fn(&str) -> bool,
    pre_clipboard: bool,
    counts: &mut Counts,
) -> Folder {
    let raw = text(node, "Name").unwrap_or_default();
    let name = raw.trim().replace('/', "-");
    let name = if name.is_empty() {
        "Folder".to_string()
    } else {
        name
    };
    Folder {
        id: Uuid::new_v4(),
        name,
        parent,
        settings: settings_for(node, inherits, pre_clipboard, counts),
        profile: None,
    }
}

/// Builds the connection for an RDP connection node; `None` when it is skipped.
fn connection_for(
    node: &RawNode,
    folder: Option<FolderId>,
    inherits: &dyn Fn(&str) -> bool,
    pre_clipboard: bool,
    counts: &mut Counts,
) -> Option<Connection> {
    if !is_rdp(node) {
        counts.non_rdp += 1;
        return None;
    }
    let host_text = node.attrs.get("Hostname").map_or("", |h| h.trim());
    let (host, text_port) = split_host_port(host_text);
    if host.is_empty() {
        counts.no_host += 1;
        return None;
    }
    let mut connection = Connection::new(&host);
    if let Some(name) = text(node, "Name").filter(|n| !n.trim().is_empty()) {
        connection.name = name.trim().to_string();
    }
    connection.folder = folder;
    connection.favorite = flag(node, "Favorite") && !inherits("InheritFavorite");
    connection.settings = settings_for(node, inherits, pre_clipboard, counts);
    if let Some(port) = text_port
        .and_then(|p| p.parse::<u16>().ok())
        .filter(|p| *p != 0)
    {
        connection.settings.port = Some(port);
    }
    Some(connection)
}

/// Stores the credentials of a connection when it has a password (inherited or own).
fn push_credentials(
    plan: &mut ImportPlan,
    connection: &Connection,
    here: &Effective,
    counts: &mut Counts,
) {
    if here.external {
        counts.external += 1;
        return;
    }
    let Some(password) = here.password.as_ref() else {
        return;
    };
    let Some(username) = here.username.clone() else {
        counts.no_user += 1;
        return;
    };
    let credentials = Credentials {
        username,
        domain: here.domain.clone(),
        password: copy_secret(password),
    };
    plan.credentials.push((connection.id, credentials));
}

/// The values in effect for a node: its own, or those of the parent when it inherits them.
fn effective_of(
    node: &RawNode,
    parent: &Effective,
    own_password: Option<SecretString>,
    inherits: &dyn Fn(&str) -> bool,
) -> Effective {
    let provider = !inherits("InheritExternalCredentialProvider") && provider_set(node);
    let via_api = !inherits("InheritUserViaAPI") && text(node, "UserViaAPI").is_some();
    // A child that takes its user name or password from an external parent has none either.
    let from_parent =
        parent.external && (inherits("InheritUsername") || inherits("InheritPassword"));
    let external = provider || via_api || from_parent;
    Effective {
        username: if inherits("InheritUsername") {
            parent.username.clone()
        } else {
            text(node, "Username")
        },
        domain: if inherits("InheritDomain") {
            parent.domain.clone()
        } else {
            text(node, "Domain")
        },
        password: if external {
            None
        } else if inherits("InheritPassword") {
            parent.password.as_ref().map(copy_secret)
        } else {
            own_password
        },
        external,
    }
}

/// The settings that a folder or connection carries itself.
fn settings_for(
    node: &RawNode,
    inherits: &dyn Fn(&str) -> bool,
    pre_clipboard: bool,
    counts: &mut Counts,
) -> ConnectionSettings {
    let (display, smart_sizing) = resolution(node, inherits("InheritResolution"));
    let gateway = gateway(
        node,
        inherits("InheritRDGatewayUsageMethod") || inherits("InheritRDGatewayHostname"),
    );
    if matches!(gateway, Some(Gateway::RdGateway { .. })) {
        counts.gateways += 1;
    }
    ConnectionSettings {
        port: if inherits("InheritPort") {
            None
        } else {
            number(node, "Port")
        },
        username: plain(node, "Username", inherits("InheritUsername")),
        domain: plain(node, "Domain", inherits("InheritDomain")),
        admin_session: if inherits("InheritUseConsoleSession") {
            None
        } else {
            optional_flag(node, "ConnectToConsole")
        },
        display,
        smart_sizing,
        color_depth: colors(node, inherits("InheritColors"), counts),
        clipboard: clipboard(node, inherits("InheritRedirectClipboard"), pre_clipboard),
        gateway,
        ..Default::default()
    }
}

/// Clipboard from `RedirectClipboard`. Files before 2.7 have no attribute and share the
/// clipboard, as those mRemoteNG versions always did.
fn clipboard(node: &RawNode, inherit: bool, pre_clipboard: bool) -> Option<ClipboardMode> {
    if inherit {
        return None;
    }
    let redirect = match node.attrs.get("RedirectClipboard") {
        Some(value) => value.trim().eq_ignore_ascii_case("true"),
        None => pre_clipboard,
    };
    Some(if redirect {
        ClipboardMode::Text
    } else {
        ClipboardMode::Off
    })
}

/// Display mode and smart sizing from `Resolution`.
fn resolution(node: &RawNode, inherit: bool) -> (Option<DisplayMode>, Option<bool>) {
    let Some(value) = node.attrs.get("Resolution").filter(|_| !inherit) else {
        return (None, None);
    };
    match value.to_ascii_lowercase().as_str() {
        "fittowindow" => (Some(DisplayMode::FitWindow), None),
        "fullscreen" => (Some(DisplayMode::Fullscreen), None),
        "smartsize" => (Some(DisplayMode::FitWindow), Some(true)),
        other => (
            fixed_size(other).map(|(width, height)| DisplayMode::Fixed { width, height }),
            None,
        ),
    }
}

/// Width and height from a name such as `res1920x1080`.
fn fixed_size(name: &str) -> Option<(u16, u16)> {
    let (width, height) = name.strip_prefix("res")?.split_once('x')?;
    let width: u16 = width.parse().ok()?;
    let height: u16 = height.parse().ok()?;
    (width > 0 && height > 0).then_some((width, height))
}

/// Colour depth from `Colors`; 256 colours become 16 bit and are counted.
fn colors(node: &RawNode, inherit: bool, counts: &mut Counts) -> Option<ColorDepth> {
    let value = node.attrs.get("Colors").filter(|_| !inherit)?;
    match value.to_ascii_lowercase().as_str() {
        "colors15bit" | "colors16bit" => Some(ColorDepth::Bpp16),
        "colors24bit" | "colors32bit" => Some(ColorDepth::Bpp32),
        "colors256" => {
            counts.colors_256 += 1;
            Some(ColorDepth::Bpp16)
        }
        _ => None,
    }
}

/// RD Gateway from the usage method and host; `Never` becomes an explicit direct connection.
fn gateway(node: &RawNode, inherit: bool) -> Option<Gateway> {
    if inherit {
        return None;
    }
    let usage = node.attrs.get("RDGatewayUsageMethod")?.to_ascii_lowercase();
    match usage.as_str() {
        "never" => Some(Gateway::Direct),
        "always" | "detect" => gateway_host(node),
        _ => None,
    }
}

/// The gateway of usage `Always` or `Detect`; no host means no gateway.
fn gateway_host(node: &RawNode) -> Option<Gateway> {
    let raw = node.attrs.get("RDGatewayHostname").map_or("", |h| h.trim());
    let (host, port_text) = split_host_port(raw);
    if host.is_empty() {
        return Some(Gateway::Direct);
    }
    let port = port_text
        .and_then(|p| p.parse::<u16>().ok())
        .filter(|p| *p != 0)
        .unwrap_or(DEFAULT_GATEWAY_PORT);
    // Only "Yes" means the target's credentials; SmartCard, external providers and tokens do not.
    let use_target_credentials = node
        .attrs
        .get("RDGatewayUseConnectionCredentials")
        .is_some_and(|v| v.eq_ignore_ascii_case("yes"));
    Some(Gateway::RdGateway {
        host,
        port,
        use_target_credentials,
    })
}

/// Splits `host`, `host:port`, `[v6]:port` or a bare IPv6 address into host and raw port text.
fn split_host_port(value: &str) -> (String, Option<&str>) {
    if let Some(rest) = value.strip_prefix('[') {
        if let Some((host, after)) = rest.split_once(']') {
            let port = after.strip_prefix(':');
            return (host.trim().to_string(), port.map(str::trim));
        }
    }
    if value.matches(':').count() == 1 {
        let (host, port) = value.split_once(':').unwrap_or((value, ""));
        return (host.trim().to_string(), Some(port.trim()));
    }
    (value.to_string(), None)
}

/// Sentences for the user, with counts only.
fn warnings(counts: &Counts) -> Vec<String> {
    let mut out = Vec::new();
    if counts.non_rdp > 0 {
        let n = counts.non_rdp;
        out.push(format!(
            "{n} SSH, VNC or other {} {} skipped. FerroLink opens only Remote Desktop.",
            noun(n, "connection", "connections"),
            verb(n)
        ));
    }
    if counts.no_host > 0 {
        let n = counts.no_host;
        out.push(format!(
            "{n} {} without a host {} skipped.",
            noun(n, "connection", "connections"),
            verb(n)
        ));
    }
    if counts.unknown > 0 {
        let n = counts.unknown;
        out.push(format!(
            "{n} {} of an unknown type {} skipped.",
            noun(n, "entry", "entries"),
            verb(n)
        ));
    }
    if counts.too_deep > 0 {
        let n = counts.too_deep;
        out.push(format!(
            "{n} {} nested deeper than {MAX_FOLDER_LEVELS} levels {} not created; their connections went to the deepest folder.",
            noun(n, "folder", "folders"),
            verb(n)
        ));
    }
    push_password_warnings(&mut out, counts);
    if counts.gateways > 0 {
        let n = counts.gateways;
        out.push(format!(
            "{n} {} {} kept, but FerroLink does not use RD Gateway yet.",
            noun(n, "gateway setting", "gateway settings"),
            verb(n)
        ));
    }
    if counts.colors_256 > 0 {
        let n = counts.colors_256;
        out.push(format!(
            "{n} {} 256 colors, which FerroLink does not offer; 16 bit is used instead.",
            noun(n, "entry uses", "entries use")
        ));
    }
    out
}

/// Warnings about passwords, users and providers that could not be carried over.
fn push_password_warnings(out: &mut Vec<String>, counts: &Counts) {
    if counts.undecryptable > 0 {
        let n = counts.undecryptable;
        out.push(format!(
            "{n} {} could not be decrypted and {} not imported.",
            noun(n, "password", "passwords"),
            verb(n)
        ));
    }
    if counts.dpapi > 0 {
        let n = counts.dpapi;
        out.push(format!(
            "{n} {} protected by Windows (DPAPI) and {} not imported.",
            noun(n, "password is", "passwords are"),
            verb(n)
        ));
    }
    if counts.external > 0 {
        let n = counts.external;
        out.push(format!(
            "{n} {} {} the user name or password from an external credential provider and {} imported without a password.",
            noun(n, "connection", "connections"),
            noun(n, "gets", "get"),
            verb(n)
        ));
    }
    if counts.no_user > 0 {
        let n = counts.no_user;
        out.push(format!(
            "{n} {} had no user name and {} not imported.",
            noun(n, "password", "passwords"),
            verb(n)
        ));
    }
    if counts.folder_passwords > 0 {
        let n = counts.folder_passwords;
        out.push(format!(
            "The {} of {n} {} {} not imported: FerroLink folders have no password store. Connections that inherited {} keep the password.",
            noun(n, "password", "passwords"),
            noun(n, "folder", "folders"),
            verb(n),
            if n == 1 { "it" } else { "them" }
        ));
    }
}

/// Singular for one, plural otherwise.
fn noun(n: usize, one: &'static str, many: &'static str) -> &'static str {
    if n == 1 {
        one
    } else {
        many
    }
}

/// `was` for one, `were` otherwise.
fn verb(n: usize) -> &'static str {
    noun(n, "was", "were")
}

/// Settings of a node that were copied for the children.
fn copy_effective(source: &Effective) -> Effective {
    Effective {
        username: source.username.clone(),
        domain: source.domain.clone(),
        password: source.password.as_ref().map(copy_secret),
        external: source.external,
    }
}

/// A second copy of a secret string; the copy is wiped when dropped too.
fn copy_secret(secret: &SecretString) -> SecretString {
    SecretString::from(secret.expose_secret().to_owned())
}

/// True when the connection node uses the RDP protocol (mRemoteNG compares names ignoring case).
fn is_rdp(node: &RawNode) -> bool {
    node.attrs
        .get("Protocol")
        .is_some_and(|p| p.eq_ignore_ascii_case("RDP"))
}

/// True when the node names an external credential provider other than `None`.
fn provider_set(node: &RawNode) -> bool {
    node.attrs
        .get("ExternalCredentialProvider")
        .is_some_and(|p| !p.trim().is_empty() && !p.trim().eq_ignore_ascii_case("None"))
}

/// Value of an attribute as written; empty text is `None`.
fn text(node: &RawNode, key: &str) -> Option<String> {
    node.attrs
        .get(key)
        .filter(|value| !value.is_empty())
        .cloned()
}

/// Non-empty raw attribute text (used for encrypted values).
fn non_empty<'a>(node: &'a RawNode, key: &str) -> Option<&'a str> {
    node.attrs
        .get(key)
        .map(String::as_str)
        .filter(|value| !value.trim().is_empty())
}

/// Text of an attribute, `None` when the field inherits.
fn plain(node: &RawNode, key: &str, inherit: bool) -> Option<String> {
    if inherit {
        None
    } else {
        text(node, key)
    }
}

/// True when the boolean attribute is `true` (mRemoteNG writes lower case).
fn flag(node: &RawNode, key: &str) -> bool {
    node.attrs
        .get(key)
        .is_some_and(|value| value.trim().eq_ignore_ascii_case("true"))
}

/// The boolean attribute, `None` when absent.
fn optional_flag(node: &RawNode, key: &str) -> Option<bool> {
    node.attrs
        .get(key)
        .map(|value| value.trim().eq_ignore_ascii_case("true"))
}

/// A positive number from an attribute, `None` when absent or zero.
fn number(node: &RawNode, key: &str) -> Option<u16> {
    node.attrs
        .get(key)
        .and_then(|value| value.trim().parse::<u16>().ok())
        .filter(|value| *value != 0)
}
