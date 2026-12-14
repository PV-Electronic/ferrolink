//! Owned by T-013: .rdp file parsing, writing and mapping (Contract C3).

use std::path::Path;

use crate::model::{Connection, ResolvedSettings};

/// Parsed content of a .rdp file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RdpFile {
    /// Ordered entries as found: (name, type char 's'|'i'|'b', raw value).
    pub entries: Vec<(String, char, String)>,
    /// Lines that could not be parsed are skipped and described here (never a hard error).
    pub warnings: Vec<String>,
}

/// Errors of .rdp handling.
#[derive(Debug, thiserror::Error)]
pub enum RdpFileError {
    /// File system failure.
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    /// A line is not `name:type:value`.
    #[error("invalid line {line}: {text}")]
    InvalidLine { line: usize, text: String },
    /// The file names no server.
    #[error("missing full address")]
    NoAddress,
}

impl RdpFile {
    /// Parses UTF-16LE (with or without BOM) or UTF-8.
    pub fn parse(_bytes: &[u8]) -> Result<Self, RdpFileError> {
        todo!()
    }

    /// Reads and parses a file.
    pub fn read(_path: &Path) -> Result<Self, RdpFileError> {
        todo!()
    }

    /// BOM + CRLF, as mstsc writes.
    pub fn to_utf16le_bytes(&self) -> Vec<u8> {
        todo!()
    }

    /// Writes the file.
    pub fn write(&self, _path: &Path) -> Result<(), RdpFileError> {
        todo!()
    }

    /// Value of an entry, case-insensitive name.
    pub fn get(&self, _name: &str) -> Option<&str> {
        todo!()
    }

    /// Replaces or appends an entry.
    pub fn set(&mut self, _name: &str, _ty: char, _value: &str) {
        todo!()
    }
}

/// A connection created from a .rdp file.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportedRdp {
    /// The connection.
    pub connection: Connection,
    /// Things that were ignored or changed.
    pub warnings: Vec<String>,
}

/// Maps a .rdp file to a connection.
pub fn to_connection(_file: &RdpFile) -> Result<ImportedRdp, RdpFileError> {
    todo!()
}

/// Builds a .rdp file for a connection.
pub fn from_connection(_conn: &Connection, _resolved: &ResolvedSettings) -> RdpFile {
    todo!()
}
