# Production Readiness Tracker

Working checklist for the security / one-to-one / production-readiness
implementation. Status values: **Discovered → Investigated → Implemented →
Tested → Verified**. Nothing is marked Verified until an automated test
covers it and passes against real PostgreSQL where database behaviour matters.

This document is maintained during the implementation. It is not an audit.

## Product invariant

ChummaTag is one-to-one only: exactly two human participants per match and
per conversation; a person may have many approved devices but devices are
never counted as participants. No group chat, group matching, rooms or feeds.

## P0 - production-blocking security

| Item | Where | Status |
|---|---|---|
| OTP consumption is atomic, single-use, transaction-scoped | `services/identity-service/src/handlers.rs` | Tested (`otp_cannot_be_verified_twice_concurrently`) |
| OTP attempt limit enforced atomically under concurrency | identity handlers + `migrations/identity` | Tested (`otp_attempt_limit_is_enforced_atomically`) |
| Real SMS OTP delivery adapter (provider-backed) | `crates/platform-adapters/src/sms.rs` | Implemented (Twilio; credentials required to exercise) |
| OTP never returned/logged in production | identity handlers | Implemented (dev-gated; production validates provider) |
| OTP hashed with dedicated pepper, expiry, max attempts | identity + config | Tested |
| Phone + IP rate limits on OTP request/verify | identity handlers | Implemented (phone limits tested; gateway must set `x-client-ip`) |
| No phone-number enumeration differences | identity handlers | Investigated (same limits regardless of account existence) |
| One consistent token flow (no HS256/Supabase split-brain) | `crates/authentication`, `docs/AUTH.md` | Tested (jwt round-trip/rejection tests) |
| JWT validation pins algorithm, issuer, audience, expiry | `crates/authentication/src/jwt.rs` | Tested |
| Session revocation checked per request | `crates/authentication/src/extract.rs` | Tested (existing auth_flow) |
| Refresh rotation is transactional + atomic, replay revokes session | identity handlers | Tested (`full_auth_flow...`, `concurrent_refresh...`) |
| Revocation / reuse audit events persist | identity `auth_events` | Tested (asserted via session revocation behaviour) |
| Unknown APP_ENV / AUTH_MODE rejected (fail closed) | `crates/config` | Tested |
| Production rejects weak/default secrets, dev MFA seeds, dev OTP | `crates/config`, admin bootstrap | Tested |
| Admin TOTP replay prevention + login throttling + audit | `services/admin-service` | Implemented (replay atomic; per-IP throttle) |
| Admin MFA recovery procedure | `services/admin-service` | Implemented, Tested: offline `admin-service reset-mfa --email … --yes` rotates the secret, clears lockout, revokes sessions and audits the reset (`admin_flow` test) |

## P1 - one-to-one enforcement, safety, E2EE, chat/media, deletion, infra

| Item | Where | Status |
|---|---|---|
| Conversation has exactly two participants (DB-enforced) | `migrations/messaging/0012_one_to_one_integrity.sql` | Tested (`one_to_one_integrity`) |
| Conversation creation validates match, consent, block, status | chat `internal_create_conversation` | Tested: the match must exist, be `active` and belong to exactly the two requested users (either order), and blocked pairs are refused; pair/match dedupe keeps one active conversation (`a_conversation_requires_an_existing_match`, `a_conversation_rejects_an_unmatched_match`, `a_conversation_rejects_a_match_for_another_pair`, `at_most_one_active_conversation_per_pair`) |
| Mutual Tag only; skip/expired/blocked/suspended cannot match | matching handlers | Tested for skip, expiry, blocks, restrictions and suspension (`tag_then_skip_never_matches`, `blocked_users_cannot_decide`, `restricted_users_cannot_decide`, `suspended_accounts_cannot_decide`, `outsider_cannot_decide_and_expired_pair_returns_expired`); `require_auth` additionally rejects suspended/banned/deleted accounts on every request |
| Duplicate concurrent matches impossible | matching + DB uniques | Tested (`concurrent_mutual_tags_create_exactly_one_match`: the advisory lock serializes, the unique pair index is the backstop) |
| Unmatch closes conversation | matching handlers | Tested (`unmatch_closes_the_conversation_through_the_outbox`) |
| Discovery filters blocks, status, mutual age range | discovery handlers | Implemented, Tested: age consent applied both ways, blocked pairs hidden from cards (`crossed_paths`), and suspended/banned/deleted accounts rejected on every request by `require_auth` |
| Real backend reporting (category, target, conversation, state) | trust-safety + Rune UI | Implemented, Tested: server validates target existence, duplicate suppression and conversation membership (reporter and target must be participants); the Rune Report screen offers all categories, optional details and posts the conversation context |
| Consent-based evidence submission with audit | trust-safety + admin | Implemented, Tested: reporters attach evidence only to their own report and only after explicit consent, with MIME/size limits and a stored SHA-256. Moderators see metadata and view bytes through the admin console; every view writes a `viewed` chain-of-custody event naming the moderator plus a `platform.audit_logs` entry, and responses are `nosniff`/`sandbox`/`no-store`. Tests cover consent, ownership, type rejection, metadata-only listing, custody actor, audit row and unknown evidence (`evidence_is_consented_owned_and_moderator_access_is_logged`, `evidence_views_are_audited_and_served_safely`) |
| Blocking enforced symmetrically everywhere | matching/chat/discovery/notifications | Tested in matching and chat; discovery now hides an existing pair from crossed-path cards as soon as either side blocks (fixed, `crossed_paths` test). Notifications are user-scoped and carry no sender identity |
| Moderation restrictions enforced in request paths | matching/chat | Tested: matching decisions (`restricted_users_cannot_decide`), chat send and attachment upload (`restricted_peer_cannot_message`), discovery session start checks active restrictions |
| E2EE lifecycle, device approval/revocation verified | chat e2ee | Review docs; regression tests |
| Transparency key pinned in client; checkpoint verified | Rune + chat | Tested: the client verifies the hash chain, the signed checkpoint and its pin (rewritten history, backwards checkpoints and broken chains are refused); the chat service's log chain has its own tamper-evidence test |
| Chat/media authorization, limits, quotas, MIME checks | chat handlers | Partially fixed per CRYPTO_REVIEW; attachment MIME is now additionally verified against the actual bytes (magic numbers + dimension bounds) through the shared validation engine, alongside the existing size/quota/membership checks |
| Centralized input validation (field-aware, country-aware, cross-field, content classification) | `crates/validation` + every service + Rune | Implemented, Tested: one dependency-free engine used by all nine services and the mobile client. Field-purpose-aware text rules (international names, prose, messages, notes, emails, OTP, language tags, usernames, money), ISO-3166 country metadata (dialling codes, currencies, postal rules), country-aware phone parsing, cross-field/business rules, magic-number upload checks and a stable `validation.*` error-code vocabulary. Unit and matrix tests cover multilingual valid input, wrong content per field, boundaries, hostile payloads and Unicode edges (`cargo test -p chummatag-validation`); `docs/VALIDATION.md` documents the architecture and how to add a field |
| Durable account deletion orchestration with per-service acks, retries and status | identity `deletion_jobs`/`deletion_tasks` + worker | Tested (`account_deletion_is_durable_and_revokes_access`) |
| Per-service erasure completeness (discovery encounters, profile avatar files, chat identifiers/media, matching matches, trust-safety evidence) | service purge handlers | Tested for discovery data model; docs/PRIVACY_RETENTION.md written |
| Data retention policy | docs + code | Implemented (policy documented; backup/legal retention gaps listed) |
| Gateway rate limits, body limits, timeouts, trusted proxy | api-gateway | Implemented and tested: CIDR-based trusted proxies, forwarding-header stripping, `x-client-ip`, per-endpoint policies, `Retry-After`; shared multi-instance store implemented (`REDIS_URL`) |
| Shared (multi-instance) rate-limit store | api-gateway | Implemented, Tested: Redis-backed counters (atomic Lua INCR+EXPIRE, per-policy prefixes) selected by `REDIS_URL`, with the in-memory limiter as fallback if Redis is unreachable; integration test runs against real Redis (CI provides a redis service) |
| Scoped internal service credentials | authentication/internal | Implemented, Tested: the one shared token is gone. Each caller presents its own `INTERNAL_CREDENTIAL_<SERVICE>`, receivers hold a code-defined caller-to-scope ACL, and every internal route group requires its scope (401 unknown/missing, 403 scope mismatch). Constant-time comparison over all credentials, duplicate callers/tokens refused, production rejects weak/placeholder/reused values. Middleware tests cover accept, wrong scope, wrong/missing/empty token and duplicate credentials; `docs/AUTH.md` documents the matrix |
| Least-privilege DB roles used consistently | infra + compose | Implemented: one login role per service with schema-scoped grants (`infrastructure/postgres/service_grants.sql`); compose now wires every service's `{SERVICE}_DATABASE_URL` to its own role (previously only chat), while migrations still run on the owner URL. Chat reads only `matching.matches` beyond its own schema (for conversation validation). Not yet Verified: grants are exercised only when services run against PostgreSQL with those roles |
| Container hardening (non-root, pinned images, caps) | Dockerfile, compose | Implemented: the runtime image runs as non-root `app` (UID 10001) with an owned uploads dir; base and infra images are pinned by tag + digest; backends drop all capabilities with `no-new-privileges` and `init`, postgres/redis forbid privilege escalation. `docker compose config` and `docker build --check` pass; the full image build is not exercised in CI |
| Operational monitoring without secret/content logging | observability + services | Implemented, Tested: JSON structured logs, `/healthz`, `/readyz` and Prometheus `/metrics` on every service through the shared `serve` bootstrap; aggregates only, never paths/bodies/content (`docs/OPERATIONS.md`). Scrape and alert configuration is deployment-specific |
| UTF-8 BOM in migration 0011 removed; all migrations clean | `migrations/` | Implemented (byte-level scan clean; fresh-DB run pending) |
| CI: fmt, clippy, check, tests, Rune compile/tests, DB migration tests | `.github/workflows` | Verified (Actions green on `c2ec521`, PR #2) |

## P2 - mobile, admin console, trusted contact, notifications, UI/UX

| Item | Where | Status |
|---|---|---|
| Rune module split without behaviour change | `apps/mobile/rune/src` | Implemented, Tested: `state/` and `screens/` are module trees; `cargo check --locked`, fmt and the Rune test suite pass |
| Onboarding resumes from server truth in one order | Rune + identity/profile services | Implemented, Tested: identity only knows the birthdate step, so the client merges `/v1/profile/me` before routing and never enters Main until that merge succeeds. Order: birthday → profile → interests → preferences (ending with the discovery-privacy explanation). Saved profile, interests, looking-for, age range, languages and discoverability are restored; nothing is hardcoded. The OTP screen keeps six real inputs, adds a polling-driven resend cooldown and one-at-a-time verification. 102 Rune tests plus a new profile-service PostgreSQL integration test (`profile_flow`) pass |
| Discover/Matches/Chats/Security Centre/Safety/Profile screens real | Rune | Implemented, Tested: reviewed screen by screen; every action calls a real endpoint (sessions/cards/decisions, chat load/send/attachments/plan, unmatch, block, report, device verification, emergency info, passcode/devices/backup, profile editing). 57 Rune tests cover rendering and state transitions |
| Trusted contact + safety check-in persist server-side | contract + Rune + service | Implemented, Tested: safety contracts, `migrations/trust_safety/0003`, owner-scoped endpoints (`/v1/safety/trusted-contacts`, `/v1/safety/checkins`), Rune Security Centre + chat card. 6 trust-safety integration tests and 51 Rune tests pass. Alert delivery to the trusted contact waits on notifications (Workstream H) |
| Real FCM push delivery with outbox/retries | notification service | Implemented, Tested: FCM HTTP v1 sender with service-account OAuth (RS256 JWT exchanged for a cached access token), dead tokens revoked instead of retried, exponential backoff in the outbox; 10 notification tests pass. Real delivery still needs FCM credentials in the deployment (`FCM_MODE=fcm`, `FCM_CREDENTIALS_PATH`) |
| Admin console sections with real data, RBAC, search/pagination | admin service | Implemented, Tested: server-rendered console with RBAC and audited handlers; the moderation queue now supports search (category, details, user-id prefix) and paginated results (25/page) backed by the trust-safety internal API; 6 admin integration tests pass |
| Premium UI polish, accessible states, reduced motion | Rune ui/screens | Discovered |

## P3 - additional one-to-one features

Deferred until the P0/P1 work is stable: verified badges, QR verification,
voice notes/calls, disappearing messages, attachment expiry, icebreakers,
interest suggestions, better recovery, device migration.

## Push and CI enforcement

| Layer | Status |
|---|---|
| `AGENTS.md` mandatory pre-push policy | Implemented |
| `scripts/check-rust-ci.ps1` / `.sh` | Implemented, Tested (full pass) |
| `.githooks/pre-push` + `core.hooksPath` | Implemented, Tested (blocks a failing check with exit 1; allows a green push) |
| GitHub Actions on every branch push | Verified (both jobs green on `c2ec521`) |
| Branch protection on `main` | Verified via API: required checks `Format, lint and test` + `Rune mobile client compile`, strict, no force pushes, no deletions, admins enforced, PR required |

## Verification commands

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets
cargo check --workspace --all-targets
cargo test --workspace --all-targets
cargo check --manifest-path apps/mobile/rune/Cargo.toml --all-targets --locked
cargo test  --manifest-path apps/mobile/rune/Cargo.toml
```
