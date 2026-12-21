# Contributing to ChummaTag

Read [`AGENTS.md`](AGENTS.md) first: it defines the mandatory pre-push policy
(fmt, check, clippy with `-D warnings`, tests, then push, then verify GitHub
Actions).

## Setup

1. Install stable Rust (with `rustfmt` and `clippy`), Docker, and Git.
2. Copy `.env.example` to `.env`.
3. Start PostgreSQL: `docker compose up -d postgres`.
4. Install the repository hooks once:

   ```sh
   git config core.hooksPath .githooks
   ```

## Before every push

```powershell
# Windows
./scripts/check-rust-ci.ps1
```

```sh
# Linux / Git Bash
scripts/check-rust-ci.sh
```

The `.githooks/pre-push` hook runs the same checks automatically and blocks the
push on failure. Never bypass it with `--no-verify`.

## Guidelines

- ChummaTag is strictly one-to-one: never add group chat, rooms or feeds.
- Keep authorization server-side; add a regression test for every security fix.
- Schema changes are new migration files.
- Do not commit secrets; `.env` stays local.
- Never weaken a test or a security control to make CI pass.
