//! TCP, TLS, certificate pinning and proxies.
//!
//! # Callers MUST check the certificate before sending credentials
//!
//! The TLS handshake made with [`tls_client_config`] succeeds for **any** certificate whose owner
//! holds the private key, including a self-signed or wrong one. The verifier only records what it
//! saw. After a successful handshake and before any password, hash or token is sent:
//!
//! 1. read [`PinState::outcome`]; treat `None` as a failure and close the connection;
//! 2. on [`CertCheck::Untrusted`], ask the user and close the connection on
//!    [`TrustDecision::Reject`];
//! 3. continue only on [`CertCheck::ChainValid`], [`CertCheck::PinMatched`] or the user's consent.
//!
//! A pin always decides: a certificate that differs from the pin is `Untrusted` even when the
//! system trusts it; [`PresentedCert::chain_valid`] then tells the dialog that it does.
//!
//! Each call of [`tls_client_config`] serves **one** handshake: build a new one for every
//! connection (including a reconnect). A second handshake with the same config fails.

#![forbid(unsafe_code)]

pub mod api;
mod oldtls;
pub mod rdpsec;
mod tcp;
#[cfg(test)]
mod testutil;
mod tls;
mod verifier;

pub use api::*;
