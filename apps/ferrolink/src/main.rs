//! The FerroLink binary: mode dispatch, logging and exit codes.

#![forbid(unsafe_code)]

fn main() {
    println!("ferrolink {}", env!("CARGO_PKG_VERSION"));
}
