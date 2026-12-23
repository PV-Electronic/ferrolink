# Servers that only support older TLS encryption

Status: the owner chose option B (2026-12-23). Implemented with `native-tls` (the system's library)
instead of a built-in OpenSSL, in `crates/ferrolink-transport/src/oldtls.rs`. Only TLS 1.2, only for
connections with `older_tls` on, no automatic fallback. The certificate goes through the same check
as the rustls path, with the leaf certificate only; cipher suite and chain are not reported.
The text below is the analysis made before the decision (2026-12-16).

## The problem

One tested server ends the connection during the TLS handshake with what FerroLink offers. The same
server completes a TLS 1.2 handshake with `ECDHE-RSA-AES256-SHA384`, a CBC cipher suite. No
credentials are sent in either case.

FerroLink offers only AEAD suites (AES-GCM, ChaCha20-Poly1305), because rustls implements no CBC
suites, on purpose (see `rustls::manual`, "CBC MAC-then-encrypt ciphersuites").

The server's Windows version is not confirmed. The behaviour matches Windows Server 2012 R2 or
older, where Schannel has GCM suites for ECDSA certificates but, per Microsoft's lists, not for
ECDHE with RSA certificates
([KB 2929781](https://support.microsoft.com/en-us/kb/2929781)).

The legacy-security switch does not help: it is for servers without TLS.

## Options

### A. Change the server (no FerroLink change) — recommended

1. Upgrade to Windows Server 2016 or later, which has ECDHE-RSA with AES-GCM.
2. Or give the Remote Desktop listener an ECDSA certificate (P-256 or P-384), which should let the
   server pick `ECDHE-ECDSA-AES-GCM`. On 2012 / 2012 R2 the certificate is bound by WMI or the
   registry
   ([KB 3042780](https://support.microsoft.com/en-gb/kb/3042780)).
   **Not verified:** that the 2012 R2 listener accepts an ECDSA certificate. Try it on one server
   first. The certificate changes, so a pinned connection will ask again.

### B. A second TLS library in FerroLink, switched on per connection

A switch "Allow older TLS encryption" (off by default, saved per connection, never taken from a
`.rdp` file, no automatic fallback). Only connections with the switch use the second library.

| Library | For | Against |
|---|---|---|
| `openssl` (built in, "vendored") | Same behaviour on all three systems; gives the cipher suite and the certificate chain | Large C library in every build; FerroLink must ship its security updates; slower builds, Perl needed on Windows |
| `native-tls` (Schannel, Secure Transport, OpenSSL) | Uses the system's library and its updates on Windows and macOS | Behaves differently per system; Apple has deprecated Secure Transport; the API is narrow (to check: whether it reports the cipher suite and the certificate chain) |

`openssl` is the better fit if B is chosen.

Work involved:

1. Contract change (C7): `tls_client_config` and `tls_info` expose rustls types.
2. Certificate handling again for the second library, with the same rules: a pin always decides,
   the user is asked before anything is sent, the system's trust check still applies. The current
   check is a rustls verifier and cannot be reused as it is. This is the risky part.
3. The switch in the model and the dialog; the info button shows that older encryption is in use.
4. Tests against a local server that offers only CBC, on all three systems; `cargo deny` licence
   and advisory check for the new dependencies.

Cost: large. It ends "pure Rust" for this path, and CBC suites are weaker (timing attacks of the
Lucky 13 family).

### C. CBC inside rustls — not recommended

It would mean a fork. The extension point for TLS 1.2 suites (`Tls12AeadAlgorithm` and its key
block shape) has no place for the separate MAC keys CBC needs. It would also mean writing
security-critical record code ourselves.

## Before deciding

- Read the Windows version of the affected servers.
- Count how many servers are affected. If it is a few that can be changed, take A.
