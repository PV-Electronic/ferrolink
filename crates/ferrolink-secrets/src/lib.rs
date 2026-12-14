//! Credential storage.

#![forbid(unsafe_code)]

pub mod api;
mod keyring_store;
mod memory_store;

pub use api::*;
