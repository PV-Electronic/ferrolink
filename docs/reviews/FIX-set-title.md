# Review FIX A5 (window title from the controller)

Verdict: PASS

Branch task/FIX-set-title at a0ba460, up to date with main.

## Checks
- Changed files: only `crates/ferrolink-ui/src/session/window.rs` and `mod.rs`.
- `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings` and `cargo test --locked --workspace`: all green. The unused-dependency warnings were already there and do not fail the run.

## Findings
- `WindowControl::set_title(&self, title: String)` is on the cloneable handle. It queues the title in `Pending` through `post`, like the cursor methods. `apply_pending` applies it on the event loop thread (window.rs:464).
- A title set before the window exists is stored in `options.title`, and `create` uses it (window.rs:417, 466). The window is only touched when `gfx` exists.
- `LivePorts::window` forwards `WindowOp::Title` to `control.set_title` (mod.rs:141).
- The title adds no logging. The controller's titles are "Disconnected — name" (controller.rs:389) and "name — FerroLink" with " (admin)" (controller.rs:263). They match the T-029 task text (10-mvp-tasks.md:517, 520). The host is shown only as far as the connection name already is.
- Test `set_title_is_queued_for_the_loop_thread` covers queueing and replacement. It does not run the winit path, which is acceptable here.

## Minor (no action needed)
- A title requested before `resumed` takes effect only when `apply_pending` runs after a wake. It is then written to `options.title`, so a window created later still picks it up.
