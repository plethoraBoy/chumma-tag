# E2EE / Cryptography Review

> **Disclaimer.** This is an internal, AI-assisted code review. It is **not** an
> independent third-party cryptographic audit, and it does **not** satisfy the
> "independent cryptographic review" requirement listed in `docs/E2EE.md`.
> It is a read-only review of the code and design as they exist in the working
> tree at the time below; no dynamic testing, fuzzing, or test suites were run.

## Scope and revision reviewed

The workspace is not a git repository, so there is no commit to pin. The review
covers this working-tree snapshot (local file timestamps, 2026-12-18):

| Area | Files | Snapshot |
|---|---|---|
| Docs | `docs/E2EE.md`, `docs/SAFETY.md` | 03:10 / 00:13 |
| Chat service | `services/chat-service/src/{e2ee,handlers,ws,lib,main}.rs` | 02:53–02:57 |
| Client | `apps/mobile/rune/src/{crypto,state,screens,storage,api,models,lib}.rs` | 02:47–03:14 |
| Schema | `migrations/messaging/0004_e2ee.sql`, `0005_ciphertext_messages.sql`, `0006_message_envelopes.sql` | — |

The client was being edited by another agent while this review ran. Findings are
pinned to the snapshot above; `state.rs` line numbers refer to the 03:14:40
version. Transient compile errors from the in-flight refactor are deliberately
not reported.

Not reviewed: the external `rune` framework internals (`rune::credentials`,
`ImageCache`), `vodozemac` internals, the identity service and JWT implementation,
and the discovery/matching services. The OS credential store is assumed to
behave as documented (Android Keystore / OS keychain).

## Summary

| Severity | Count |
|---|---|
| Critical | 0 |
| High | 2 |
| Medium | 8 |
| Low | 6 |
| Informational | 2 |

No critical issue was found. The core split is sound: the chat service has no
private keys or decryption path, stores only ciphertext, and never logs message
content. The two High findings are (1) any account can drain another user's
prekeys, permanently preventing new encrypted sessions, and (2) the client
silently trusts the server's device directory for multi-device fan-out, so
device injection defeats the stated threat model without user-visible warning.

## Findings

### Server (chat service)

#### S-1 · High · Any account can exhaust another user's one-time keys
`services/chat-service/src/e2ee.rs:112-169`

`claim_bundle` only rejects self-claims and blocked pairs. Any authenticated
user can call `GET /v1/chat/users/{id}/bundle` repeatedly. Each call consumes one
one-time key per active device (lines 141-166) and returns it; claimed keys are
never released or expired. The gateway allows ~240 requests/minute, so 10 keys
are gone in seconds. The client publishes 10 one-time keys once per stored
identity and never replenishes them (`apps/mobile/rune/src/state.rs:328-350`,
guarded by the persisted `device_registered` flag; `apply_registration` at
`state.rs:752-763`). There is no endpoint or UI to see or top up the count.

**Impact:** after exhaustion, every peer's claim fails with
`409 "this user has no one-time keys left"`, so no new Olm session can be
created with that user (existing sessions keep working). Because the claim is
all-or-nothing across devices, one stale device with no keys blocks the whole
user. This is an availability/integrity attack on E2EE onboarding, trivially
repeatable by any account and effectively permanent without an identity reset.
A malicious peer can also send pre-key messages that churn the victim's
single session per identity (see C-2).

**Fix:** restrict bundle claims to users with an active match/conversation (the
block check alone is not authorization), rate-limit per claimant/target, give
claims a TTL or release them when unused, do not consume a key for a device the
claimant already has a session with, and add client-side replenishment driven by
a low-water mark (the registration response already returns
`one_time_keys_available`, which the client ignores).

#### S-2 · Medium · Revocation is reversible and device enrollment is token-only
`services/chat-service/src/e2ee.rs:41-107`, `e2ee.rs:70-80`

Re-registering a device runs
`ON CONFLICT (device_id) DO UPDATE SET identity_key = EXCLUDED.identity_key, revoked_at = NULL`.
A revoked device can therefore be un-revoked, and its identity key can be
silently replaced, by anyone holding the account's bearer token. Registration
requires no proof of possession of the identity key and is never announced to
the user's other devices.

**Impact:** (a) revocation is not durable; (b) a stolen access token is enough
to enroll an attacker-controlled device, which peers' clients then include in
fan-out and encrypt to (see C-1) - token theft escalates from API access to
message plaintext. Identity-key rotation is accepted with no history or audit.

**Fix:** never clear `revoked_at`; make identity rotation an explicit,
audited action; require approval from an existing device (or a user PIN) for
enrollment; notify other devices over the WebSocket channel; keep identity-key
history per device.

#### S-3 · Medium · Attachment IDOR through text messages
`services/chat-service/src/handlers.rs:433-475`, `handlers.rs:125-129`, `handlers.rs:477-498`

Only `MessageKind::Image` validates that the attachment belongs to this
conversation and was uploaded by the sender (lines 450-463). A `Text` message
may carry any `attachment_id`; the insert binds it (line 493) and `MESSAGE_SELECT`
joins `messaging.attachments` and returns `storage_path` as `attachment_url`
(lines 125-129, 485).

**Impact:** a user who learns an attachment UUID (e.g. a former chat partner, or
from any leaked response) can obtain the media URL of another conversation by
referencing it from their own message. For legacy unencrypted attachments the
URL is the image itself. UUIDv7 is time-ordered with ~74 random bits, which
limits but does not remove exploitability.

**Fix:** validate `attachment_id` against `conversation_id` and `uploader_id`
for every message kind (or ignore it unless `kind = image`), and authorize media
downloads (see S-5).

#### S-4 · Medium · Account erasure leaves E2EE content in the database
`services/chat-service/src/handlers.rs:854-899`

`internal_purge` soft-deletes the user's messages and clears `body`, but it
leaves `messages.ciphertext`, `message_type`, `sender_device_id` and all
`message_envelopes` rows untouched (`message_envelopes` only cascades on a hard
delete, `migrations/messaging/0006_message_envelopes.sql:5`). Device identities
and one-time keys are also retained.

**Impact:** ciphertext and per-device envelopes for a deleted account remain
indefinitely, contradicting the erasure promise users expect from account
deletion (the content is unreadable without keys, but it is still the user's
data, and envelope rows link the message to recipient device ids). This is a
retention/compliance gap, not a confidentiality break.

**Fix:** in the purge transaction, `DELETE FROM message_envelopes` for the
user's messages, null `ciphertext`/`message_type`/`sender_device_id`, and remove
or anonymize device rows; add a test asserting no content remains.

#### S-5 · Medium · Media files are served without authentication
`services/chat-service/src/main.rs:34`, `services/api-gateway/src/lib.rs:470`

`/media` is a plain `ServeDir` over the whole uploads directory, outside the
auth middleware, and the gateway forwards `/media/chat` to it publicly.

**Impact:** anyone who obtains a URL can download the file. URLs are the only
secret: they appear in API responses, database rows, and potentially logs or
referrers. New attachments are ChaCha20-Poly1305 ciphertext (confidentiality
survives), but legacy plaintext images are fully exposed, and the chat service
exposes every file under the shared uploads root, not just chat attachments.

**Fix:** serve chat media through an authenticated route that checks
conversation participation, or use short-lived signed URLs; scope the directory
to the owning service; keep opaque filenames.

#### S-6 · Medium · Plaintext messages are still accepted and rendered without warning
`services/chat-service/src/handlers.rs:381-443`, `apps/mobile/rune/src/state.rs:594-610`

The send path still accepts a plaintext `body` with no ciphertext or envelopes,
and stores it. The client renders `message.body` for any message without
ciphertext, with no indication that it was not end-to-end encrypted.

**Impact:** a peer - or the chat service itself, which the threat model claims
cannot read or forge content - can inject plaintext messages that appear as
normal messages from either participant. Users cannot tell encrypted from
unencrypted traffic, and legacy plaintext rows stay indistinguishable. Message
authenticity is weaker than the E2EE claim implies.

**Fix:** after migration, reject plaintext sends for new messages (keep legacy
rows read-only), and render an explicit "not encrypted" badge for any
plaintext message.

#### S-7 · Low · WebSocket access token in the query string
`services/chat-service/src/ws.rs:16-27`

`/v1/chat/ws?token=...` puts a bearer token in the URL, which is forwarded by the
gateway and visible to any proxy or access log along the path. No such logging
exists in this repo today, but URLs are routinely logged by intermediaries.

**Fix:** send `Authorization: Bearer` (the gateway tunnels TCP, so headers are
possible), or exchange the token for a short-lived single-use WS ticket.

#### S-8 · Low · Attachment upload is unbounded and inconsistent with its advertised limit
`services/chat-service/src/handlers.rs:664-729`

Uploads have no rate limit or quota; the whole base64 string is decoded into
memory before the size check (lines 692-699); the file is written (704-707)
before the DB row (710-722), leaving orphans on failure; and the conversation
is not checked for `active` status or blocks (only participation, line 670).
The client and server advertise a 5 MB limit, but no `DefaultBodyLimit` is
configured, so axum's default 2 MB JSON limit rejects uploads above roughly
1.5 MB of original bytes.

**Impact:** disk/memory abuse by any participant (gateway body limit mitigates
memory, not disk), and large encrypted attachments cannot actually be sent.

**Fix:** set an explicit body limit, enforce size while streaming, add a
per-user/conversation quota and rate limit, write after the DB insert or clean up
on failure, and check conversation state.

#### S-9 · Low · Directory and key material are only superficially validated
`services/chat-service/src/e2ee.rs:26-38`, `e2ee.rs:112-124`, `e2ee.rs:203-221`

`validate_key` only checks charset and length; it never verifies that a key
decodes to a 32-byte Curve25519 key. `list_devices` (and bundle claiming) are
open to any authenticated user, so anyone can enumerate any user's device count,
identity keys, timestamps and revocation state, and target them for S-1.
Duplicate identity keys across different devices are accepted.

**Impact:** metadata exposure and DoS; garbage keys can be registered and break
peers' sessions for that device.

**Fix:** validate key encoding/decoding server-side, restrict the directory to
conversation partners, and consider a uniqueness constraint (or explicit
history) for identity keys.

#### S-10 · Low · Claim races and unbounded key rows
`services/chat-service/src/e2ee.rs:141-160`

The `UPDATE ... WHERE id = (SELECT ... FOR UPDATE SKIP LOCKED)` returns a
spurious "no keys left" conflict when a concurrent claim holds the row. Claimed
keys are never deleted or expired (`one_time_keys` grows forever), and a device
can upload 100 keys per request with unlimited requests.

**Fix:** handle the retry/skip case, expire or release claimed keys, and cap
keys per device.

#### S-11 · Informational · Database check constraint dropped without replacement
`migrations/messaging/0006_message_envelopes.sql:14-15`

`messages_live_body_check` is dropped and never re-added; the handler is now the
only guard against empty live text messages.

**Fix:** restore a constraint (e.g. live text rows must have `ciphertext` or a
non-empty `body`; envelopes cannot be expressed in a CHECK, so document that
gap).

### Client (`apps/mobile/rune`)

#### C-1 · High · Peer devices are trusted silently; verification covers only the first device
`apps/mobile/rune/src/state.rs:896-951`, `state.rs:564-590`, `screens.rs:969-999`

On every conversation open the client overwrites its stored device map from the
server directory (`state.rs:942-945`) and replaces the peer's active device list
(`state.rs:950`). New devices are added with no alert (the "key changed" flash
only fires for a known device id when a bundle is claimed, `state.rs:903-909`).
Encryption fans out to every device in that list (`state.rs:412-455`). The
safety-number panel shows and verifies only the first active device
(`state.rs:564-579`), and "verified" is just a label - it pins nothing and gates
nothing (`state.rs:582-590`).

**Impact:** a malicious chat service (explicitly in the threat model,
`docs/E2EE.md:117-125`) or a stolen token (S-2) can add a device with its own
identity key and receive a decryptable copy of every future message, while the
contact's displayed fingerprint - still the first device - does not change.
The user's "Verify" action therefore gives false assurance in exactly the
multi-device scenario the fan-out now supports.

**Fix:** show a per-device list with a safety number per device; verify each
device out of band; pin device identity keys locally and refuse to send when
the list changes until the user approves; block on key change instead of a
transient flash.

#### C-2 · Medium · One Olm session per identity key; pre-key fallback replaces it
`apps/mobile/rune/src/crypto.rs:240-266`, `crypto.rs:135-138`, `crypto.rs:197-212`

Sessions are a `HashMap<String, Session>` keyed by peer identity. `decrypt`
tries the existing session and, on any failure, creates an inbound session from
a pre-key message and replaces the stored one (lines 254-265). Crossed sessions
(both sides send pre-key messages at once) or any pre-key message the current
session cannot decrypt will discard ratchet state.

**Impact:** message loss and permanent "Unable to decrypt" states; the docs
acknowledge the single-session limit (`docs/E2EE.md:110-113`), but the
replacement behavior is the risky part.

**Fix:** keep multiple sessions per identity (`Session` exposes a session id in
`vodozemac`), try all of them, and retire a session only after it is confirmed
dead or the peer session is superseded.

#### C-3 · Medium · Plaintext cache is memory-only while ratchet state is persisted
`apps/mobile/rune/src/state.rs:196-198`, `state.rs:952-991`, `storage.rs:20-39`

Decrypted plaintext is cached in memory (`plaintexts`), but Olm message keys are
single-use and the consumed ratchet state *is* persisted. `StoredDevice` has no
plaintext history. After an app restart, every previously decrypted message is
retried, fails (keys are gone), and is displayed as "Unable to decrypt this
message". The cache is also unbounded.

**Impact:** chat history effectively disappears after each restart; no
confidentiality impact (plaintext is not persisted at rest).

**Fix:** persist a bounded, locally encrypted history (or re-encrypt each
plaintext under a device key), and cap the in-memory cache.

#### C-4 · Medium · Identity is discarded on logout/401 and overwritten on the next sign-in
`apps/mobile/rune/src/state.rs:641-665`, `state.rs:784-787`, `state.rs:800-822`, `state.rs:328-350`

`sign_out_locally` (also called on any 401, `state.rs:784-787`) replaces the
in-memory account with a fresh one and clears the device id, but it neither
erases nor reloads the stored identity. The next sign-in does not reload from
the credential store; `register_device` then creates a new device id and
identity and `save_device` overwrites the stored one. Separately, if
`StoredDevice.user_id` is `None` (early saves), the identity is adopted by any
account (`state.rs:709-716`).

**Impact:** an expired session or a logout permanently destroys the device
identity and all history decryptability, silently. The "stored identity is only
reused by the account that created it" property has this hole.

**Fix:** reload the stored identity on sign-in, only create a new identity on an
explicit user action with a warning, erase the credential entry on logout, and
require `user_id` to match (treat `None` as unusable).

#### C-5 · Low · One-time keys are published once and never replenished
`apps/mobile/rune/src/state.rs:328-350`, `state.rs:752-763`

`register_device` runs once per stored identity (`device_registered` is
persisted) and ignores the server's remaining-key count. Combined with S-1,
prekey exhaustion is permanent.

**Fix:** re-upload when the server count drops below a threshold, and refresh
the session's device registration periodically.

#### C-6 · Low · Pickle key is stored next to the encrypted pickle
`apps/mobile/rune/src/storage.rs:20-39`, `state.rs:362-396`

`StoredDevice` contains both `pickle_key` and the pickle it encrypts, in one
credential entry. The pickle layer therefore adds nothing if that entry is
compromised; only the OS credential store protects the data. `StoredDevice`
also derives `Debug` with key material, so a future debug log would leak it.

**Impact:** defense-in-depth only; no current exploit path found.

**Fix:** rely on the credential store alone or store the pickle key in a
separate Keystore-wrapped entry; remove `Debug` from key-bearing structs;
zeroize keys on drop.

#### C-7 · Informational · UUID-based randomness and string-based safety numbers
`apps/mobile/rune/src/crypto.rs:116-124`, `state.rs:63-69`, `crypto.rs:83-114`

Keys derive from UUIDv4 bytes (OS-backed, ~122 bits per UUID - not broken, but a
nonstandard idiom), and the safety number hashes the base64 *strings* rather
than decoded key bytes, so different encodings of the same key produce
different fingerprints.

**Fix:** use `getrandom` directly; decode keys before fingerprinting.

## Design limitations already documented

These are stated in `docs/E2EE.md` (line numbers from the snapshot) and were
assessed as honest:

- Olm, not the Signal wire protocol; no PQXDH/post-quantum; no group messaging
  (`E2EE.md:23-32`). Accurate.
- Metadata is not protected (`E2EE.md:117-125`). Accurate; message sizes and
  timing are visible to the server.
- A compromised recipient device is out of scope. Reasonable.
- No secure backup/recovery and no independent cryptographic review
  (`E2EE.md:97-103`). True; the latter is why this document is not an audit.
- One Olm session per identity key, and a pre-key message can replace an
  outbound session (`E2EE.md:110-113`). Accurately documented; residual risk
  covered in C-2.
- A sender's own other devices do not receive a copy (`E2EE.md:105-109`).
  Accurate; multi-device is receive-only for the peer.
- Device directories are a snapshot from the last conversation open
  (`E2EE.md:114-115`). Accurate; the security consequence is C-1.
- Safety numbers cover the first active peer device (`E2EE.md:92-94`).
  Accurate, but the UI consequence (verification of one device while sending
  to all) is C-1.
- Moderation has no server-side decryption; only user-submitted evidence
  (`E2EE.md:136-142`). Accurate.

## What looks sound

- No private key material is ever sent to the server; only public keys and
  opaque ciphertext (verified across `e2ee.rs`, `handlers.rs`, `api.rs`,
  `state.rs`).
- The server has no decryption path, and `pg_notify` carries only a message id,
  never ciphertext (`services/chat-service/src/lib.rs:45-61`).
- Envelope reads are filtered by device ownership in both REST and WebSocket
  push paths (`handlers.rs:304-313`, `lib.rs:166-177`), and envelope writes
  reject non-participant devices and duplicates (`handlers.rs:541-563`).
- `sender_device_id` is bound to the authenticated sender's registered,
  non-revoked device (`handlers.rs:411-432`).
- Replay protection comes from the Olm ratchet, and the client tries the
  existing session before establishing a new one (`crypto.rs:244-252`).
- Attachment keys travel inside the Olm payload, never beside the ciphertext
  (`models.rs:189-199`, `state.rs:1039-1049`), and the server refuses to
  reference an encrypted attachment from a keyless message
  (`handlers.rs:464-473`).
- No plaintext, key or decrypted attachment logging was found; internal errors
  are normalized before leaving the service (`crates/common/src/error.rs:102-121`).
- SQL is parameterized; the app crate is `#![forbid(unsafe_code)]`.

## Prioritized next steps

1. **Fix prekey exhaustion** (S-1, C-5): authorize bundle claims to
   conversation partners, rate-limit per target, add claim TTL/release, avoid
   consuming keys for existing sessions, and implement client replenishment.
2. **Make device trust user-visible** (C-1): per-device safety numbers, a
   device list screen, pin keys locally, and block sending on any device-list
   change until the user approves.
3. **Harden device lifecycle** (S-2, C-4): require approval for enrollment,
   make revocation irreversible, keep identity history, reload (not discard)
   the stored identity on sign-in, and erase on logout.
4. **Authorize attachments end to end** (S-3, S-5): validate attachment
   ownership for every message kind, and serve media through an authenticated
   or signed route.
5. **Complete erasure** (S-4): delete envelopes, null ciphertext, and remove
   device rows in the purge transaction, with a regression test.
6. **Preserve history across restarts** (C-3): add an encrypted local message
   store and bound the plaintext cache.
7. **Support multiple Olm sessions per identity** (C-2) to survive crossed
   sessions and session replacement.
8. **Reject or clearly flag plaintext messages** (S-6) after the migration, with
   an explicit "not encrypted" indicator.
9. **Add deliberate request limits** (S-8, S-11): `DefaultBodyLimit`, streaming
   attachment limits, quotas, and restore the dropped DB check.
10. **Add E2EE tests for the negative cases** above (OTK exhaustion, purge
    residue, attachment IDOR, device-list change) - current tests cover the
    happy paths and per-user envelope filtering well.

## Remediation status

Changes made in response to this review. The findings above are kept as written
at review time.

| Finding | Status |
|---|---|
| S-1 prekey drain | Fixed: bundle claims and device listings require an active conversation; keys must decode to 32 bytes |
| S-2 reversible revocation / identity rotation | Fixed: revocation is durable and identity-key rotation is rejected |
| S-3 attachment IDOR | Fixed: attachment ids are rejected on non-image messages |
| S-4 erasure residue | Fixed: purge deletes envelopes, nulls ciphertext, removes device rows |
| S-5 unauthenticated media | Fixed: `/media/chat` is authenticated and scoped to the chat directory |
| S-6 plaintext messages | Mitigated: plaintext text is rejected once either side has a device; the app labels legacy plaintext "Not encrypted" |
| S-7 WS token in URL | Fixed: the WebSocket uses the `Authorization: Bearer` header |
| S-8 upload limits | Partly fixed: explicit 8 MB body limit; quotas/streaming remain |
| S-9 superficial validation | Fixed: 32-byte key check, unique identity keys, directory restricted to conversation partners |
| S-10 claim races / unbounded keys | Partly fixed: stored keys are capped and claimed rows expire; the SKIP LOCKED race remains |
| S-11 dropped check constraint | Fixed: `messages_live_body_check` restored with a `has_envelopes` column |
| C-1 silent device trust | Fixed: per-device safety numbers, pinned device set, sending blocked on change until approved |
| C-2 single session per identity | Fixed: several sessions per identity are kept |
| C-3 plaintext lost on restart | Fixed: the plaintext cache is bounded and persisted in the credential store |
| C-4 identity discarded on sign-out | Fixed: the identity is kept across sign-out and never adopted without a matching account id |
| C-5 no key replenishment | Fixed: one-time keys are topped up from the server-reported count |
| C-6 pickle key beside pickle | Partly fixed: debug output is redacted; zeroization remains open |
| C-7 fingerprint / RNG idiom | Fixed: fingerprints hash decoded key bytes and the OS RNG is used directly |

Still open: the independent third-party audit, trust-on-first-use for the
initial device set, own-other-device message copies, attachment quotas, and the
remaining claim-race detail.

