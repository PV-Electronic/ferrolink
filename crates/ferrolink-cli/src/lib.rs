//! Command-line parsing (mstsc and GNU style).

#![forbid(unsafe_code)]

pub mod api;
mod gnu;
mod help;
mod mstsc;

pub use api::*;
