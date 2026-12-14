# FerroLink — instructions for Claude Code

FerroLink is a cross-platform (macOS, Windows, Linux) RDP client and connection manager in pure Rust, built on IronRDP.
Product: FerroLink by PV-Electronic.

**Licence: MIT only.** Use the MIT licence for all project files, `Cargo.toml` `license` fields and README text. Do not use `MIT OR Apache-2.0` or add an Apache-2.0 licence file unless the project owner asks for it.

Read these before doing anything:

0. `docs/ONBOARDING.md` — prerequisites, setup, where tasks live (for humans and agents).
1. `AGENTS.md` — rules every agent follows (coding, testing, git, definition of done).
2. `docs/plan/00-overview.md` — decisions, architecture, crate map, waves.
3. `docs/plan/01-workflow.md` — how the coordinator runs parallel Haiku implementers and Sonnet reviewers.
4. `docs/plan/02-contracts.md` — the frozen public types and traits. Do not change them without a contract-change task.
5. `docs/plan/10-mvp-tasks.md` and `docs/plan/20-v1-tasks.md` — the task list.
6. `docs/plan/STATUS.md` — which tasks are done, in progress or blocked.

One-time setup (the user runs this once in the repo root):
`mkdir -p .claude/agents && cp docs/agents/*.md .claude/agents/`
This installs the subagents `ferrolink-implementer` (Haiku), `ferrolink-reviewer` (Sonnet) and `ferrolink-spike` (Sonnet).

If you are the **coordinator** (the main session): follow `docs/plan/01-workflow.md`. If `.claude/agents/` is missing, ask the user to run the setup line above first.
If you were spawned as an **implementer** or **reviewer**: you were given one task id. Work only on that task.
