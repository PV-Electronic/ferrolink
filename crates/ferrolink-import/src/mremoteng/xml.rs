//! Owned by V-013: streaming read of an mRemoteNG connections file into raw nodes.
//!
//! No DTD and no external entities: a DTD is refused. Nesting is kept on an explicit stack,
//! so no depth of nesting can overflow the call stack.

use std::collections::HashMap;

use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;
use quick_xml::XmlVersion;

use crate::api::ImportError;

/// Most `Node` elements one file may hold.
pub(super) const MAX_NODES: usize = 100_000;

/// The kind of a `Node` element, from its `Type` attribute.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NodeKind {
    /// A folder (`Type="Container"`).
    Container,
    /// A connection (`Type="Connection"`).
    Connection,
    /// Any other or missing type.
    Other,
}

/// One `Node` element with its attributes as found (passwords still encrypted).
#[derive(Debug)]
pub(super) struct RawNode {
    /// Kind from the `Type` attribute.
    pub(super) kind: NodeKind,
    /// Index of the enclosing `Node`, `None` at the top level.
    pub(super) parent: Option<usize>,
    /// Attributes by local name.
    pub(super) attrs: HashMap<String, String>,
}

/// Everything read from one XML document.
#[derive(Debug, Default)]
pub(super) struct Parsed {
    /// Attributes of the root element, by local name.
    pub(super) root_attrs: HashMap<String, String>,
    /// Text directly inside the root element (the encrypted body of a full-file encryption).
    pub(super) root_text: String,
    /// Every `Node` element in document order; a parent always comes before its children.
    pub(super) nodes: Vec<RawNode>,
}

fn malformed() -> ImportError {
    ImportError::Format("The file is not valid XML.".into())
}

/// Parses an XML document. Refuses a DTD, more than `MAX_NODES` nodes and a root that is not
/// `Connections`.
pub(super) fn parse(bytes: &[u8]) -> Result<Parsed, ImportError> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| ImportError::Format("The file is not UTF-8 text.".into()))?;
    let mut reader = Reader::from_str(text);
    let mut parsed = Parsed::default();
    // One entry per open element: the node index, or None for other elements.
    let mut open: Vec<Option<usize>> = Vec::new();
    let mut root_seen = false;
    loop {
        match reader.read_event().map_err(|_| malformed())? {
            Event::Start(start) => {
                start_element(&mut parsed, &mut open, &mut root_seen, &start)?;
            }
            Event::Empty(start) => {
                start_element(&mut parsed, &mut open, &mut root_seen, &start)?;
                // An empty element has no end event: drop what the start pushed.
                open.pop();
            }
            Event::End(_) => {
                open.pop();
            }
            Event::Text(text) => {
                if open.len() == 1 {
                    parsed.root_text.push_str(&text.xml10_content());
                }
            }
            Event::DocType(_) => {
                return Err(ImportError::Format(
                    "The file contains a DTD, which FerroLink does not read.".into(),
                ))
            }
            Event::GeneralRef(_) => {
                return Err(ImportError::Format(
                    "The file contains an unexpected entity reference.".into(),
                ))
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if !root_seen {
        return Err(ImportError::Format(
            "The file has no connections element.".into(),
        ));
    }
    Ok(parsed)
}

/// Handles one start tag: the root, a `Node`, or another element.
fn start_element(
    parsed: &mut Parsed,
    open: &mut Vec<Option<usize>>,
    root_seen: &mut bool,
    start: &BytesStart<'_>,
) -> Result<(), ImportError> {
    let name = start.local_name();
    if open.is_empty() {
        if *root_seen {
            return Err(ImportError::Format(
                "The file has more than one root element.".into(),
            ));
        }
        *root_seen = true;
        if name.as_ref() != "Connections" {
            return Err(ImportError::Format(
                "The file is not an mRemoteNG connections file.".into(),
            ));
        }
        parsed.root_attrs = attributes(start)?;
        open.push(None);
        return Ok(());
    }
    if name.as_ref() != "Node" {
        open.push(None);
        return Ok(());
    }
    if parsed.nodes.len() >= MAX_NODES {
        return Err(ImportError::Format(format!(
            "The file has more than {MAX_NODES} entries."
        )));
    }
    let attrs = attributes(start)?;
    let kind = match attrs.get("Type").map(String::as_str) {
        Some(text) if text.eq_ignore_ascii_case("Container") => NodeKind::Container,
        Some(text) if text.eq_ignore_ascii_case("Connection") => NodeKind::Connection,
        _ => NodeKind::Other,
    };
    let parent = open.iter().rev().find_map(|entry| *entry);
    parsed.nodes.push(RawNode {
        kind,
        parent,
        attrs,
    });
    open.push(Some(parsed.nodes.len() - 1));
    Ok(())
}

/// Attributes of an element by local name, values unescaped.
fn attributes(start: &BytesStart<'_>) -> Result<HashMap<String, String>, ImportError> {
    let mut map = HashMap::new();
    for attr in start.attributes() {
        let attr = attr.map_err(|_| malformed())?;
        let key = attr.key.local_name().as_ref().to_owned();
        let value = attr
            .normalized_value(XmlVersion::Implicit1_0)
            .map_err(|_| malformed())?;
        map.insert(key, value.into_owned());
    }
    Ok(map)
}
