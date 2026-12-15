# Review: FIX A6 (connect_xrdp skips without lab variables)

Verdict: PASS

- Scope: only `crates/ferrolink-session/tests/connect.rs` changed.
- fmt, clippy (-D warnings) and `cargo test --locked --workspace` are green.
- `connect_xrdp` stays `#[ignore]`. With the four `FERROLINK_XRDP_*` variables unset, `cargo test -p ferrolink-session --test connect connect_xrdp -- --ignored` prints "skipped: ..." and passes.
- Variables are read from the environment only; no host, user or password is in the code.
- Keeping the test is reasonable: `tests/xrdp.rs::connect_xrdp_session_flow` is a fuller flow (first frame, disconnect), while this one is a shorter connect check. It is not an exact duplicate. Merging the two later is optional.

Findings: none blocking. Minor: a skip prints and passes, so a typo in the variables looks like a pass (same behaviour as `tests/xrdp.rs`, so consistent).
