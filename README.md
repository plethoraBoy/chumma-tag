# ChummaTag

ChummaTag is a privacy-first social discovery and messaging platform. This
repository contains the Rust service platform, shared domain/security crates,
the Rune client, and a server-rendered staff administration console.

## Repository layout

- `services/` — API gateway, identity, profile, discovery, matching, chat,
  trust and safety, notifications, and staff administration.
- `crates/` — shared API contracts, configuration, authentication, database,
  observability, the validation engine, common utilities, and test helpers.
- `apps/mobile/rune/` — the Rune-powered client. It is a separate Cargo
  package and is intentionally excluded from the root workspace.
- `migrations/` — PostgreSQL schema migrations.
- `infrastructure/` — local database initialization and deployment assets.
- `docs/` — design, safety, encryption, security review, and legal documents.

The current repository does not contain a separate Next.js/browser client.
The staff console is rendered by the Axum admin service; the Rune application
is the end-user client.

## Local development

Prerequisites: stable Rust, Cargo, Docker with the Compose plugin, and
PowerShell or a POSIX shell.

1. Create a local environment file:
   - Windows PowerShell: `Copy-Item .env.example .env`
   - macOS/Linux: `cp .env.example .env`
2. Start PostgreSQL: `docker compose up -d postgres`
3. Install the repository hooks once: `git config core.hooksPath .githooks`
4. Check the Rust workspace:

```sh
cargo fmt --all -- --check
cargo check --workspace --all-targets
cargo test --workspace --all-targets
```

Or run every CI check with one command:

```powershell
./scripts/check-rust-ci.ps1   # Windows
```

```sh
scripts/check-rust-ci.sh      # Linux / Git Bash
```

`AGENTS.md` defines the mandatory pre-push policy: no push until formatting,
compilation, Clippy (`-D warnings`) and the full test suite pass, and the
GitHub Actions run for the pushed commit is verified.

Authentication design (single token flow, OTP lifecycle, refresh rotation,
admin MFA) is documented in `docs/AUTH.md`. Current implementation status is
tracked in `docs/PRODUCTION_READINESS.md`.

The integration-test helpers use `TEST_DATABASE_URL` when provided. Otherwise
they use the local development PostgreSQL URL from the test utilities. The
database test helper creates and drops isolated databases, so the configured
database user must be allowed to create databases.

Run an individual backend service with its package name, for example:

```sh
cargo run -p chummatag-api-gateway
cargo run -p chummatag-identity-service
cargo run -p chummatag-profile-service
cargo run -p chummatag-discovery-service
cargo run -p chummatag-matching-service
cargo run -p chummatag-chat-service
cargo run -p chummatag-trust-safety-service
cargo run -p chummatag-notification-service
cargo run -p chummatag-admin-service
```

The service URLs and ports are configured in `.env.example`. Start the
dependencies required by a service before running it.

Run the standalone Rune client with:

```sh
cargo run --manifest-path apps/mobile/rune/Cargo.toml
```

## Security notes

- Treat `.env` values as local development defaults only. Replace all
  development secrets before deploying and never commit real credentials.
- The admin console uses staff authentication with MFA, server-side role
  checks, CSRF tokens and audited actions. Keep these controls in the server.
- Message encryption and device identity code are security-sensitive. Review
  `docs/E2EE.md`, `docs/CRYPTO_REVIEW.md` and the migration plan before
  changing cryptographic flows.

## Continuous integration

GitHub Actions checks formatting, runs Clippy and checks/tests the Rust
workspace against PostgreSQL 16 on pushes and pull requests.
