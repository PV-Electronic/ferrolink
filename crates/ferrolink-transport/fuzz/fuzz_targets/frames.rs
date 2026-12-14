//! Feeds arbitrary bytes to the Standard RDP Security layer. It must never panic.
//! Run: `cargo +nightly fuzz run frames` from `crates/ferrolink-transport`.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    ferrolink_transport::rdpsec::fuzz_frames(data);
});
