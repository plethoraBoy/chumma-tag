# AGENTS.md

Instructions for every AI coding agent and developer working on ChummaTag.

## MANDATORY RULE: RUST CI BEFORE EVERY PUSH

Before every Git push, you MUST:

1. Run `cargo fmt --all -- --check`.
2. Run `cargo check --workspace --all-targets --all-features`.
3. Run `cargo clippy --workspace --all-targets --all-features -- -D warnings`.
4. Run `cargo test --workspace --all-features`.
5. Run all additional required checks from GitHub Actions (including the
   standalone Rune mobile client check).
6. Fix every failure.
7. Repeat all checks until they pass.
8. Review the final Git diff.
9. Only then commit and push.
10. After pushing, verify GitHub Actions for the exact pushed commit.

If any check fails, pushing is prohibited.

Never bypass Git hooks, skip tests, disable linting, weaken assertions, or
conceal errors.

This policy applies to every feature, bug fix, refactor, dependency update,
migration, documentation change that affects the build, and every future push.

A successful local run is not sufficient. Verify the corresponding GitHub
Actions run after every push.

The one-command runner is `scripts/check-rust-ci.ps1` (Windows PowerShell) or
`scripts/check-rust-ci.sh` (Linux / Git Bash). The `.githooks/pre-push` hook runs
the same checks automatically when hooks are installed.

## Install the hooks once per clone

```sh
git config core.hooksPath .githooks
```

Git hooks can be bypassed with `--no-verify`; GitHub branch protection is the
independent enforcement layer, so never rely on the hook alone.

## Project architecture

- ChummaTag is strictly **one-to-one**: exactly two human participants per
  match and per conversation. A person may have several approved devices, but
  devices are never participants. Never add group chat, group matching, rooms
  or feeds.
- Rust workspace: `crates/` (shared), `services/` (nine Axum/Tokio/SQLx
  services), `apps/mobile/rune` (Rune client, excluded from the workspace),
  `migrations/` (per-schema SQL), `infrastructure/`, `docs/`.
- PostgreSQL is one database with one schema per service; each service owns its
  schema and its own migration history.
- Preserve the existing architecture unless a documented engineering reason
  requires a change.

## Working rules

- Inspect before changing; do not duplicate existing functionality.
- Never commit secrets or real credentials; `.env` is local only.
- Do not log tokens, OTP codes, passwords, encryption keys or message content.
- Authorization is enforced server-side, never only in the UI.
- Every schema change is a migration; never edit an applied migration except
  to fix an encoding defect that prevented it from running.
- Do not weaken security or privacy controls to make a check pass.
- Update `docs/PRODUCTION_READINESS.md` when a tracked item changes status.
