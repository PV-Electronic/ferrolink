//! Owned by V-014: RDCMan `.rdg` import (schema 3, programVersion 2.7 to 2.93).
//!
//! The file is read as a stream of XML events. Every element that matters becomes a node in an
//! arena, in document order, so a node's parent always has a smaller index. Nothing recurses.

use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::path::Path;

use ferrolink_core::model::{
    ColorDepth, Connection, ConnectionSettings, DisplayMode, Folder, Gateway,
};
use quick_xml::escape::unescape;
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;
use uuid::Uuid;

use crate::api::{ImportError, ImportPlan};

/// Largest file that is read.
const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
/// Largest number of XML elements.
const MAX_ELEMENTS: usize = 100_000;
/// Deepest XML element nesting.
const MAX_DEPTH: usize = 10_000;
/// Deepest folder level, the file's folder being level 1 (the store's limit).
const MAX_FOLDER_LEVEL: usize = 32;
/// Gateway port when the host name has none.
const DEFAULT_GATEWAY_PORT: u16 = 443;
/// Folder name when a file or group has none.
const FALLBACK_FOLDER: &str = "Folder";
/// Message for files saved by an older RDCMan (schema 1 or 2).
const OLD_SCHEMA: &str = "This file was saved by an older version of Remote Desktop Connection Manager. Open it in version 2.7 or later, save it, and import it again.";
/// Message for files from a newer schema than this import reads.
const NEW_SCHEMA: &str = "This file uses a newer Remote Desktop Connection Manager file format, which this version of FerroLink does not support yet.";
/// Element names whose subtrees are not imported (smart groups, favorites, recents).
const IGNORED_PREFIXES: &[&str] = &["smart", "favorite", "recent"];

/// What an element of the file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    File,
    Group,
    Server,
    Profile,
}

/// One element that matters: a file, group, server or credentials profile.
#[derive(Debug)]
struct Node {
    kind: Kind,
    parent: Option<usize>,
    /// Leaf text by path below the node: `name` or `section/name`.
    fields: BTreeMap<String, String>,
    /// `inherit` attribute of each direct child element that has one.
    inherit: BTreeMap<String, String>,
}

/// An open element while the file is read.
struct Frame {
    name: String,
    node: Option<usize>,
    ignored: bool,
    text: String,
}

/// Parser state: the element stack and the nodes found so far.
struct Parser {
    nodes: Vec<Node>,
    frames: Vec<Frame>,
    elements: usize,
    passwords: usize,
    seen_root: bool,
}

/// Counts of things that are not imported, for the warnings.
#[derive(Default)]
struct Counts {
    passwords: usize,
    missing_profiles: usize,
    empty_names: usize,
    bad_ports: usize,
    too_deep: usize,
    gateways: usize,
}

/// User name and domain of a credentials profile.
#[derive(Clone)]
struct Login {
    user: Option<String>,
    domain: Option<String>,
}

/// Reads an RDCMan file.
pub(crate) fn plan(path: &Path) -> Result<ImportPlan, ImportError> {
    let text = read_text(path)?;
    let parsed = parse(&text)?;
    Ok(build(parsed))
}

/// A format error with a fixed sentence.
/// A refusal for the user: the message as a capitalised sentence with a full stop.
fn format_err(message: &str) -> ImportError {
    let mut chars = message.chars();
    let sentence = match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
        None => String::new(),
    };
    let sentence = if sentence.ends_with('.') {
        sentence
    } else {
        format!("{sentence}.")
    };
    ImportError::Format(sentence)
}

/// Reads the file, refusing files over the size limit, and decodes its text.
fn read_text(path: &Path) -> Result<String, ImportError> {
    let io_err = |source: std::io::Error| ImportError::Io {
        path: path.to_path_buf(),
        source,
    };
    let file = std::fs::File::open(path).map_err(io_err)?;
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(io_err)?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(format_err("the file is larger than 64 MB"));
    }
    decode(&bytes)
}

/// UTF-16 with BOM (either byte order), or UTF-8 with or without BOM.
fn decode(bytes: &[u8]) -> Result<String, ImportError> {
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return decode_utf16(rest, u16::from_le_bytes);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return decode_utf16(rest, u16::from_be_bytes);
    }
    let body = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    std::str::from_utf8(body)
        .map(str::to_owned)
        .map_err(|_| format_err("the file is not valid UTF-8 text"))
}

/// Decodes UTF-16 code units in the given byte order.
fn decode_utf16(bytes: &[u8], order: fn([u8; 2]) -> u16) -> Result<String, ImportError> {
    let invalid = || format_err("the file is not valid UTF-16 text");
    if !bytes.len().is_multiple_of(2) {
        return Err(invalid());
    }
    let (pairs, _) = bytes.as_chunks::<2>();
    let units: Vec<u16> = pairs.iter().map(|p| order(*p)).collect();
    String::from_utf16(&units).map_err(|_| invalid())
}

/// Parses the XML text into nodes. Refuses DTDs and too many or too deep elements.
fn parse(text: &str) -> Result<Parsed, ImportError> {
    let mut reader = Reader::from_str(text);
    let mut parser = Parser::new();
    loop {
        let event = reader
            .read_event()
            .map_err(|_| format_err("the file is not valid XML"))?;
        match event {
            Event::Eof => break,
            Event::Start(e) => parser.start(&e)?,
            Event::Empty(e) => {
                parser.start(&e)?;
                parser.end();
            }
            Event::End(_) => parser.end(),
            Event::Text(t) => {
                let raw = t.xml10_content();
                let value = unescape(&raw).map_err(|_| format_err("the file is not valid XML"))?;
                parser.text(&value);
            }
            Event::CData(c) => parser.text(&c.into_inner()),
            Event::GeneralRef(r) => parser.text(&entity(&r)?),
            Event::DocType(_) => return Err(format_err("the file has a DTD, which is not read")),
            _ => {}
        }
    }
    if !parser.seen_root {
        return Err(format_err(
            "the file is not a Remote Desktop Connection Manager file",
        ));
    }
    Ok(Parsed {
        nodes: parser.nodes,
        passwords: parser.passwords,
    })
}

/// Everything read from the file.
struct Parsed {
    nodes: Vec<Node>,
    passwords: usize,
}

/// The text of a general reference such as `&amp;` or `&#38;`.
fn entity(r: &quick_xml::events::BytesRef<'_>) -> Result<String, ImportError> {
    if let Ok(Some(c)) = r.resolve_char_ref() {
        return Ok(c.to_string());
    }
    let raw = r.clone().into_inner();
    let text = match &*raw {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        _ => return Err(format_err("the file uses an entity that is not read")),
    };
    Ok(text.to_owned())
}

/// The value of an attribute, as text.
fn attr(e: &BytesStart<'_>, name: &str) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| a.key.as_ref() == name)
        .and_then(|a| a.normalized_value(quick_xml::XmlVersion::Implicit1_0).ok())
        .map(|v| v.into_owned())
}

/// The local name of an element, as text.
fn local_name(e: &BytesStart<'_>) -> Result<String, ImportError> {
    let local = e.local_name();
    let name: &str = local.as_ref();
    Ok(name.to_owned())
}

/// True for names whose subtree is not imported.
fn is_ignored_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    IGNORED_PREFIXES.iter().any(|p| lower.contains(p))
}

/// True for the element names that hold a password.
fn is_password_name(name: &str) -> bool {
    name.eq_ignore_ascii_case("password") || name.eq_ignore_ascii_case("gatewaypassword")
}

impl Parser {
    /// An empty parser.
    fn new() -> Self {
        Self {
            nodes: Vec::new(),
            frames: Vec::new(),
            elements: 0,
            passwords: 0,
            seen_root: false,
        }
    }

    /// Opens an element: checks the limits and creates a node if the element is one.
    fn start(&mut self, e: &BytesStart<'_>) -> Result<(), ImportError> {
        self.elements += 1;
        if self.elements > MAX_ELEMENTS {
            return Err(format_err("the file has too many entries"));
        }
        if self.frames.len() >= MAX_DEPTH {
            return Err(format_err("the file is nested too deeply"));
        }
        let name = local_name(e)?;
        if !self.seen_root {
            self.check_root(&name, e)?;
        }
        let parent_ignored = self.frames.last().is_some_and(|f| f.ignored);
        let parent_node = self.frames.last().and_then(|f| f.node);
        let mut frame = Frame {
            name: name.clone(),
            node: None,
            ignored: parent_ignored,
            text: String::new(),
        };
        if !parent_ignored {
            if let (Some(p), Some(value)) = (parent_node, attr(e, "inherit")) {
                self.nodes[p].inherit.insert(name.clone(), value);
            }
            self.classify(&name, &mut frame);
        }
        self.frames.push(frame);
        Ok(())
    }

    /// The first element must be the RDCMan root with a schema this import reads.
    fn check_root(&mut self, name: &str, e: &BytesStart<'_>) -> Result<(), ImportError> {
        self.seen_root = true;
        if name != "RDCMan" {
            return Err(format_err(
                "the file is not a Remote Desktop Connection Manager file",
            ));
        }
        match attr(e, "schemaVersion").as_deref().map(str::trim) {
            None | Some("3") => Ok(()),
            Some(version) => match version.parse::<u32>() {
                Ok(n) if n < 3 => Err(format_err(OLD_SCHEMA)),
                _ => Err(format_err(NEW_SCHEMA)),
            },
        }
    }

    /// Makes the element a node when its kind and place allow it; otherwise its subtree is ignored.
    fn classify(&mut self, name: &str, frame: &mut Frame) {
        if is_ignored_name(name) {
            frame.ignored = true;
            return;
        }
        let kind = match name {
            "file" => Kind::File,
            "group" => Kind::Group,
            "server" => Kind::Server,
            "credentialsProfile" => Kind::Profile,
            _ => return,
        };
        let parent = self.nearest_node();
        let parent_kind = parent.map(|p| self.nodes[p].kind);
        let allowed = match kind {
            Kind::File => parent.is_none(),
            Kind::Group | Kind::Server => matches!(parent_kind, Some(Kind::File | Kind::Group)),
            Kind::Profile => matches!(parent_kind, None | Some(Kind::File)),
        };
        if !allowed {
            frame.ignored = true;
            return;
        }
        frame.node = Some(self.nodes.len());
        self.nodes.push(Node {
            kind,
            parent,
            fields: BTreeMap::new(),
            inherit: BTreeMap::new(),
        });
    }

    /// The index of the nearest open node.
    fn nearest_node(&self) -> Option<usize> {
        self.nearest_node_with_frame().map(|(node, _)| node)
    }

    /// The nearest open node and the index of its frame.
    fn nearest_node_with_frame(&self) -> Option<(usize, usize)> {
        self.frames
            .iter()
            .enumerate()
            .rev()
            .find_map(|(i, f)| f.node.map(|n| (n, i)))
    }

    /// Closes the innermost element and stores its text when it is a leaf of a node.
    fn end(&mut self) {
        let Some(frame) = self.frames.pop() else {
            return;
        };
        if frame.ignored || frame.node.is_some() {
            return;
        }
        let text = frame.text.trim().to_owned();
        if is_password_name(&frame.name) && !text.is_empty() && self.nearest_node().is_some() {
            self.passwords += 1;
        }
        if text.is_empty() {
            return;
        }
        let leaf = self.frames.len();
        let Some((node, at)) = self.nearest_node_with_frame() else {
            return;
        };
        let key = match leaf - at {
            1 => frame.name,
            2 => format!("{}/{}", self.frames[at + 1].name, frame.name),
            _ => return,
        };
        self.nodes[node].fields.insert(key, text);
    }

    /// Adds text to the innermost open element.
    fn text(&mut self, value: &str) {
        if let Some(top) = self.frames.last_mut() {
            top.text.push_str(value);
        }
    }
}

/// Text of a field of a node, trimmed; `None` when absent or blank.
fn value(node: &Node, key: &str) -> Option<String> {
    node.fields
        .get(key)
        .map(|v| v.trim())
        .filter(|v| !v.is_empty())
        .map(str::to_owned)
}

/// Positive port or size number.
fn positive(text: &str) -> Option<u16> {
    text.trim().parse::<u16>().ok().filter(|v| *v > 0)
}

/// `true`/`1` and `false`/`0`, in any case.
fn yes_no(text: &str) -> Option<bool> {
    match text.trim().to_ascii_lowercase().as_str() {
        "true" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    }
}

/// Splits `host`, `host:port` or `[v6]:port`. The flag is set when a port is present but invalid.
fn split_host_port(raw: &str) -> (String, Option<u16>, bool) {
    if let Some((host, after)) = raw.strip_prefix('[').and_then(|r| r.split_once(']')) {
        return match after.strip_prefix(':') {
            Some(port) => (host.to_owned(), positive(port), positive(port).is_none()),
            None => (host.to_owned(), None, !after.is_empty()),
        };
    }
    match raw.split_once(':') {
        Some((host, port)) if !port.contains(':') => {
            (host.to_owned(), positive(port), positive(port).is_none())
        }
        _ => (raw.to_owned(), None, false),
    }
}

/// True unless the section says it inherits from its parent.
fn explicit(node: &Node, section: &str) -> bool {
    node.inherit
        .get(section)
        .is_none_or(|v| !v.trim().eq_ignore_ascii_case("FromParent"))
}

/// Folder name: `/` becomes `-`, an empty name becomes the fallback.
fn folder_name(raw: Option<String>) -> String {
    let cleaned = raw.unwrap_or_default().replace('/', "-");
    let cleaned = cleaned.trim();
    if cleaned.is_empty() {
        FALLBACK_FOLDER.to_owned()
    } else {
        cleaned.to_owned()
    }
}

/// Credentials profiles of the file, by lower-case name.
fn profile_table(nodes: &[Node]) -> HashMap<String, Login> {
    let mut table = HashMap::new();
    for node in nodes.iter().filter(|n| n.kind == Kind::Profile) {
        let Some(name) = value(node, "profileName") else {
            continue;
        };
        let login = Login {
            user: value(node, "userName"),
            domain: value(node, "domain"),
        };
        table.entry(name.to_lowercase()).or_insert(login);
    }
    table
}

/// Logon user name and domain. A profile named in the file fills what the section lacks.
fn logon(
    node: &Node,
    s: &mut ConnectionSettings,
    profiles: &HashMap<String, Login>,
    c: &mut Counts,
) {
    let mut user = value(node, "logonCredentials/userName");
    let mut domain = value(node, "logonCredentials/domain");
    if user.is_none() {
        if let Some(name) = value(node, "logonCredentials/profileName") {
            match profiles.get(&name.to_lowercase()) {
                Some(login) => {
                    user = login.user.clone();
                    domain = domain.or_else(|| login.domain.clone());
                }
                None => c.missing_profiles += 1,
            }
        }
    }
    s.username = user;
    s.domain = domain;
}

/// Display mode from the remote desktop section.
fn display(node: &Node) -> Option<DisplayMode> {
    if value(node, "remoteDesktop/fullScreen").and_then(|v| yes_no(&v)) == Some(true) {
        return Some(DisplayMode::Fullscreen);
    }
    if value(node, "remoteDesktop/sameSizeAsClientArea").and_then(|v| yes_no(&v)) == Some(true) {
        return Some(DisplayMode::FitWindow);
    }
    let size = value(node, "remoteDesktop/size")?;
    let (width, height) = size.split_once(['x', 'X'])?;
    Some(DisplayMode::Fixed {
        width: positive(width)?,
        height: positive(height)?,
    })
}

/// Colour depth; only 16 and 32 bits are mapped, other values inherit.
fn color_depth(node: &Node) -> Option<ColorDepth> {
    match value(node, "remoteDesktop/colorDepth")?
        .parse::<u32>()
        .ok()?
    {
        15 | 16 => Some(ColorDepth::Bpp16),
        24 | 32 => Some(ColorDepth::Bpp32),
        _ => None,
    }
}

/// Gateway of an explicit gateway section: a switched-off gateway is `Direct` (it overrides
/// the folder); an enabled one needs a host name; credential sharing is the target credentials.
fn gateway(node: &Node) -> Option<Gateway> {
    if value(node, "gatewaySettings/enabled").and_then(|v| yes_no(&v)) == Some(false) {
        return Some(Gateway::Direct);
    }
    let (host, port, _) = split_host_port(&value(node, "gatewaySettings/hostName")?);
    if host.is_empty() {
        return None;
    }
    let shares = value(node, "gatewaySettings/credSharing").and_then(|v| yes_no(&v)) == Some(true);
    Some(Gateway::RdGateway {
        host,
        port: port.unwrap_or(DEFAULT_GATEWAY_PORT),
        use_target_credentials: shares,
    })
}

/// True for an RD Gateway that is in use (not switched off).
fn is_active_gateway(gateway: &Option<Gateway>) -> bool {
    matches!(gateway, Some(Gateway::RdGateway { .. }))
}

/// Copies the settings of a file, group or server section by section.
fn apply_settings(
    node: &Node,
    s: &mut ConnectionSettings,
    profiles: &HashMap<String, Login>,
    c: &mut Counts,
) {
    if explicit(node, "logonCredentials") {
        logon(node, s, profiles, c);
    }
    if explicit(node, "connectionSettings") {
        s.port = value(node, "connectionSettings/port").and_then(|v| positive(&v));
        s.admin_session =
            value(node, "connectionSettings/connectToConsole").and_then(|v| yes_no(&v));
    }
    if explicit(node, "remoteDesktop") {
        s.display = display(node);
        s.color_depth = color_depth(node);
    }
    if explicit(node, "gatewaySettings") {
        s.gateway = gateway(node);
    }
}

/// Connection from a server node; `None` when it has no host name.
fn server_connection(
    node: &Node,
    profiles: &HashMap<String, Login>,
    c: &mut Counts,
) -> Option<Connection> {
    let raw = value(node, "properties/name")?;
    let (host, name_port, bad_port) = split_host_port(&raw);
    if bad_port {
        c.bad_ports += 1;
    }
    if host.is_empty() {
        return None;
    }
    let mut conn = Connection::new(&host);
    if let Some(display_name) = value(node, "properties/displayName") {
        conn.name = display_name;
    }
    apply_settings(node, &mut conn.settings, profiles, c);
    if conn.settings.port.is_none() {
        conn.settings.port = name_port;
    }
    Some(conn)
}

/// For each node, the folder node that holds its contents: the node itself for a file or a
/// group within the level limit; deeper groups are not created and their contents go to the
/// nearest folder that is. Parents always come before children, so one forward pass is enough.
fn homes(nodes: &[Node], c: &mut Counts) -> Vec<Option<usize>> {
    let mut level = vec![0usize; nodes.len()];
    let mut home: Vec<Option<usize>> = vec![None; nodes.len()];
    for (i, node) in nodes.iter().enumerate() {
        let parent = node.parent;
        let parent_level = parent.map_or(0, |p| level[p]);
        let parent_home = parent.and_then(|p| home[p]);
        match node.kind {
            Kind::File => {
                level[i] = 1;
                home[i] = Some(i);
            }
            Kind::Group => {
                level[i] = parent_level + 1;
                if level[i] <= MAX_FOLDER_LEVEL {
                    home[i] = Some(i);
                } else {
                    c.too_deep += 1;
                    home[i] = parent_home;
                }
            }
            Kind::Server => {
                level[i] = parent_level;
                home[i] = parent_home;
            }
            Kind::Profile => {}
        }
    }
    home
}

/// Folders and connections of the parsed file, with warnings.
fn build(parsed: Parsed) -> ImportPlan {
    let nodes = parsed.nodes;
    let mut c = Counts {
        passwords: parsed.passwords,
        ..Counts::default()
    };
    let profiles = profile_table(&nodes);
    let home = homes(&nodes, &mut c);
    let folder_ids: Vec<Option<Uuid>> = nodes
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let folder = matches!(n.kind, Kind::File | Kind::Group) && home[i] == Some(i);
            folder.then(Uuid::new_v4)
        })
        .collect();
    let mut plan = ImportPlan::default();
    for (i, node) in nodes.iter().enumerate() {
        if let (Some(id), true) = (folder_ids[i], matches!(node.kind, Kind::File | Kind::Group)) {
            plan.folders
                .push(folder_of(node, id, &folder_ids, &home, &profiles, &mut c));
        }
        if node.kind == Kind::Server {
            let folder = home[i].and_then(|h| folder_ids[h]);
            match server_connection(node, &profiles, &mut c) {
                Some(mut conn) => {
                    conn.folder = folder;
                    plan.connections.push(conn);
                }
                None => c.empty_names += 1,
            }
        }
    }
    c.gateways = plan
        .folders
        .iter()
        .filter(|f| is_active_gateway(&f.settings.gateway))
        .count()
        + plan
            .connections
            .iter()
            .filter(|x| is_active_gateway(&x.settings.gateway))
            .count();
    plan.warnings = warnings(&c);
    plan
}

/// The folder of a file or group node.
fn folder_of(
    node: &Node,
    id: Uuid,
    folder_ids: &[Option<Uuid>],
    home: &[Option<usize>],
    profiles: &HashMap<String, Login>,
    c: &mut Counts,
) -> Folder {
    let parent = node
        .parent
        .and_then(|p| home[p])
        .and_then(|h| folder_ids[h]);
    let mut settings = ConnectionSettings::default();
    apply_settings(node, &mut settings, profiles, c);
    Folder {
        id,
        name: folder_name(value(node, "properties/name")),
        parent,
        settings,
        profile: None,
    }
}

/// One warning per kind of thing that was not imported; singular and plural are both written out.
fn warnings(c: &Counts) -> Vec<String> {
    let mut out = Vec::new();
    match c.passwords {
        0 => {}
        1 => out.push(
            "1 password was not imported, because Windows protects it for one user account."
                .to_owned(),
        ),
        n => out.push(format!(
            "{n} passwords were not imported, because Windows protects them for one user account."
        )),
    }
    match c.missing_profiles {
        0 => {}
        1 => out.push("1 entry uses a credentials profile that is not in the file; no user name was taken from it.".to_owned()),
        n => out.push(format!("{n} entries use a credentials profile that is not in the file; no user name was taken from it.")),
    }
    match c.empty_names {
        0 => {}
        1 => out.push("1 server without a host name was skipped.".to_owned()),
        n => out.push(format!("{n} servers without a host name were skipped.")),
    }
    match c.bad_ports {
        0 => {}
        1 => out.push("1 server name had an invalid port, which was ignored.".to_owned()),
        n => out.push(format!(
            "{n} server names had an invalid port, which was ignored."
        )),
    }
    match c.too_deep {
        0 => {}
        1 => out.push(format!("1 group nested deeper than {MAX_FOLDER_LEVEL} levels was not created; its servers went to the deepest folder.")),
        n => out.push(format!("{n} groups nested deeper than {MAX_FOLDER_LEVEL} levels were not created; their servers went to the deepest folder.")),
    }
    match c.gateways {
        0 => {}
        1 => out.push(
            "1 gateway setting was kept, but FerroLink does not use RD Gateway yet.".to_owned(),
        ),
        n => out.push(format!(
            "{n} gateway settings were kept, but FerroLink does not use RD Gateway yet."
        )),
    }
    out
}
