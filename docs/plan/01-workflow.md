# 01 — Workflow: parallel Haiku implementers, Sonnet reviewers

The coordinator is the main Claude Code session (any strong model). It never writes feature code itself; it schedules, spawns, merges and keeps `STATUS.md` current.

## Roles

| Role | Agent file | Model | Does |
|---|---|---|---|
| Coordinator | (main session) | Opus or Sonnet | Picks ready tasks, spawns agents, merges, updates STATUS.md |
| Implementer | `.claude/agents/ferrolink-implementer.md` | `haiku` | Implements one task on its branch, writes hand-off note |
| Spike / contract agent | `.claude/agents/ferrolink-spike.md` | `sonnet` | Spikes (S*), scaffold T-000, contracts T-001, acceptance runs |
| Reviewer | `.claude/agents/ferrolink-reviewer.md` | `sonnet` | Reviews one task branch against its task; verdict PASS or CHANGES |

## Coordinator setup

- Worktrees: the coordinator creates each task's worktree and branch itself (`git worktree add ../wt-<ID> -b task/<ID>-<slug> main`) and passes the path in the prompt. Implementers never create branches.
- Prompt: paste the task's full section from the task file into the prompt (do not make Haiku search the large task file), plus the paths of the spike notes it reads.
- Build speed: give every worktree its own `target/` (leave `CARGO_TARGET_DIR` unset). Never share one target directory between worktrees: cargo can then run another worktree's stale test binary and report success. Use `RUSTC_WRAPPER=sccache` if parallel wgpu builds are too slow.
- `Cargo.lock`: T-000 declares all dependencies up front, so the lock rarely changes. On a merge conflict: `git checkout --theirs Cargo.lock && cargo metadata --format-version 1 > /dev/null`, then re-run checks.

## Contract review after spikes

When a spike merges, the coordinator reads its "Plan changes recommended" section and, if a contract or task text must change, runs a contract-change task `C-<n>` (spike agent) before any dependant starts. Tasks already running that touch the changed contract are paused, re-based onto main after `C-<n>` merges, and re-run their checks.

## Coordinator loop

```
repeat:
  1. Read docs/plan/STATUS.md. A task is READY when status = todo and every id in "Depends" is merged.
  2. Choose up to 4 READY tasks from the current wave whose "Owns" paths do not overlap.
  3. For each: set status = in-progress in STATUS.md, then spawn the agent named in the task's "Model"
     in the worktree created for it (do not also set isolation "worktree",
     which would make a second one) and this prompt:
        "You are the <role> for task <ID>. Work in <worktree path>. Read CONTRIBUTING.md, docs/plan/01-workflow.md (Task rules), docs/plan/02-contracts.md and
         the section '<ID>' in docs/plan/<file>. Implement it on branch task/<ID>-<slug>.
         Finish with the hand-off note docs/handoff/<ID>.md."
     Run them in parallel (background).
  4. When an implementer finishes with Status ready-for-review or needs-manual:
       first merge main into the task branch (git merge main) and re-run fmt/clippy/test, so
       semantic conflicts between disjoint tasks show up before review. Then
       spawn ferrolink-reviewer (Sonnet) on the same worktree with:
        "Review task <ID> on branch task/<ID>-<slug> per your agent instructions."
  5. Reviewer verdict:
       PASS     → merge branch into main (no fast-forward: git merge --no-ff), run the full check
                  (fmt, clippy, test) on main, set status = merged.
       CHANGES  → send the review file to the same implementer (SendMessage) to fix; if that agent has
                  ended, spawn a new implementer on the same worktree with the task section plus the
                  review file. Max 2 rounds.
                  After 2 failed rounds, re-assign the task to the spike agent (Sonnet) and note it.
       BLOCKED  → set status = blocked with the reason; create a follow-up or contract-change task.
  6. If main's check fails after a merge, revert the merge commit and set the task back to CHANGES.
until every task of the milestone is merged
```

## Parallelism rules

- Two tasks may run together only if their **Owns** lists are disjoint. Shared files (root `Cargo.toml`, `Cargo.lock`, `docs/plan/STATUS.md`) are written by the coordinator only.
- Implementers request new workspace dependencies in their hand-off note; the coordinator adds them to `[workspace.dependencies]` before spawning, or right before merging.
- At most 4 implementers at once, to keep review and merge manageable.
- `Cargo.lock` conflicts at merge: the coordinator resolves by running `cargo update -w` on main after merging.

## Contract changes

A change to `docs/plan/02-contracts.md` (types or trait signatures) needs its own task `C-<n>` run by the spike agent: update the doc, the code in `model.rs` / `api.rs`, and every call site. All in-progress tasks touching that contract wait.

## Review protocol

The reviewer writes `docs/reviews/<ID>.md`:

```
# Review <ID>
Verdict: PASS | CHANGES | BLOCKED
Checks run: fmt / clippy / test results (tail)
Acceptance criteria: one line per "Done when" item → met / not met (+ evidence: test name or file:line)
Required tests present: list → present / missing
Findings (most severe first):
  1. [blocker|major|minor] file:line — problem — required fix
Scope: files changed outside "Owns" → none | list (always a blocker)
Security: secrets in logs/Debug/files? unsafe? unwrap? → findings
```

PASS requires: all checks green, every automated "Done when" met (manual items are listed, not judged), every required test present and meaningful, no blocker or major finding, no files outside Owns.

## STATUS.md

The coordinator keeps one row per task: id, title, wave, model, depends, status (todo, in-progress, review, changes, merged, blocked), branch, notes.

## Spikes

Spikes produce knowledge, not product code. Each writes `docs/notes/<spike-id>.md` with: question, answer (yes/no/partly), evidence, exact crate names and versions, code snippets the follow-up tasks must use, and changes recommended to the plan. Spike code lives in `spikes/<id>/` (excluded from the workspace default members) and is not merged into product crates. The coordinator reads every spike note and updates affected task sections before scheduling dependants.

## Task rules

When a task file and these rules disagree, the task file wins for that task only.

### Scope

- Work on exactly one task id. Read that task in `docs/plan/10-mvp-tasks.md` or `docs/plan/20-v1-tasks.md` in full before writing code.
- Only create or edit files listed under **Owns** in your task. You may read anything.
- If you need a change in a file you do not own, stop and write it under "Blocked / requests" in your hand-off note. Do not edit it.
- Never change a type or signature in `docs/plan/02-contracts.md` or in the code that implements it (`crates/ferrolink-core/src/model.rs`, `crates/*/src/api.rs`). If a contract is wrong, report it; the coordinator creates a contract-change task.
- Do not add features the task does not ask for. Do not "improve" unrelated code.

### Git

- Work on branch `task/<TASK-ID>-<short-slug>` (for example `task/T-014-cli-parser`). The coordinator creates a git worktree for you.
- Small commits with messages `<TASK-ID>: <what changed>`.
- Never force-push, never rewrite history, never merge into `main` yourself. The coordinator merges after review.

### Done and hand-off

Run the three checks of [CONTRIBUTING.md](../../CONTRIBUTING.md#before-you-hand-off) and paste the tail of the output into the hand-off note.

**Automated vs manual "Done when" items.** An item is *manual* when it needs a lab Windows server, a GUI check on an OS you cannot run, real user files, a GitHub Actions run or a release tag. Do what you can (for example a documented command to run), list each manual item under "Manual verification" in the hand-off with the exact steps, and use Status `needs-manual` instead of `ready-for-review`. Reviewers judge only the automated items; manual items are executed by the user or by the acceptance runs T-033 / V-042.

Create `docs/handoff/<TASK-ID>.md`:

```
# <TASK-ID> hand-off
Status: ready-for-review | needs-manual | blocked
Branch: task/...
Summary: 2–5 lines of what was built.
Files changed: list
Tests added: list of test names
Check output: tail of fmt/clippy/test
Deviations from task: none | list with reason
Blocked / requests: none | list
```

Reviewers do not write feature code. They may fix typos in their own review file only.
