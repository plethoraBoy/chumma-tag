# End-to-End Encryption

Status: **in progress**. Private messaging is being moved to device-side
encryption. This document states exactly what the current code provides, what
it does not, and what must be finished before messaging can be called
end-to-end encrypted.

## Protocol actually used

ChummaTag uses **Olm**, as implemented by the maintained, Apache-2.0
[`vodozemac`](https://crates.io/crates/vodozemac) library (the cryptographic
core used by Matrix clients, written by the Matrix.org Foundation).

Olm provides:

- An X3DH-style triple-Diffie-Hellman handshake over Curve25519 identity keys,
  with Ed25519 signatures binding one-time keys to identities.
- A **Double Ratchet** for asynchronous one-to-one messaging: per-message keys,
  forward secrecy and post-compromise security.
- Authenticated encryption (AES-256-CBC + HMAC-SHA-256) with replay
  protection through the ratchet's message keys.

What this is **not**:

- It is **not** the Signal Protocol wire protocol, and we do not claim that
  name.
- It does **not** include **PQXDH** or any post-quantum protection. No
  post-quantum claim is made anywhere in this project.
- It is not Megolm (no group messaging).

We do not implement, modify or invent cryptographic algorithms ourselves; the
protocol state machine is entirely inside `vodozemac`.

## Architecture

```
Rune app (device)                       Axum chat service              PostgreSQL
-----------------                       ------------------              ----------
identity keys (private)  -- never sent ----------------------------->  (nothing)
one-time keys (private)                  prekey directory  <--------   one_time_keys
                                        device registry   <--------   device_identities
plaintext -> Olm encrypt per peer device -> envelopes
                                        store/route       -------->   messages + message_envelopes
peer envelope -> Olm decrypt
```

The chat service validates authorization and metadata, stores and delivers
ciphertext. It has no private keys and no decryption path.

## Implemented today

- Device identity and one-time-key generation on the device (`vodozemac`).
- Public key directory: upload identity key + one-time keys, claim a peer's
  bundle, one-time keys are consumed atomically.
- Device directory: `GET /v1/chat/users/{id}/devices` lists a user's devices
  (public identity keys, including revoked ones) so clients can resolve
  `sender_device_id` and show key-change alerts; blocks hide it.
- Ciphertext storage on messages (`ciphertext`, `message_type`,
  `sender_device_id`) plus per-device envelopes (`message_envelopes`); the
  server stores empty plaintext for encrypted rows.
- Encrypted sends are bound to the sending device: the chat service rejects
  ciphertext from unregistered or revoked devices and returns
  `sender_device_id` with every message so recipients can pick the right Olm
  session.
- Multi-device fan-out: the sender encrypts one envelope per active device of
  the peer (one Olm session per device identity) and posts them with its own
  `device_id`. The server validates every recipient device, rejects
  duplicates, and returns each reader only the envelopes addressed to their
  own devices, so a message is readable on every device of the recipient.
- Encrypted attachments (server side): uploads may be already-encrypted
  opaque bytes, stored as `application/octet-stream` without type checks; the
  server refuses to reference an encrypted attachment from a message without
  ciphertext or envelopes, so the key can only travel inside the E2EE channel.
- Crypto integration tests in `apps/mobile/rune/src/crypto.rs` cover session
  establishment, round trips, tamper rejection and ratchet behaviour.
- Chat UI session flow on the device: a device is registered after sign-in,
  opening a conversation fetches the history and the peer's device directory,
  claims bundles only when some active peer device has no session, decrypts
  each message's envelope addressed to this device in order (pre-key messages
  first) with a single-use plaintext cache, and refuses to send until every
  active peer device has a session.
- Private key persistence: the Olm account, sessions, device id, device
  identity keys and the peer's active device list are pickled (encrypted with a
  32-byte pickle key) and kept in the platform credential store
  (`rune::credentials`: Android Keystore on Android, OS keychain on desktop),
  then restored at startup. A stored identity is only reused by the account
  that created it.
- Encrypted attachments on the device: image bytes are encrypted with a fresh
  ChaCha20-Poly1305 key before upload, the key and nonce travel inside the Olm
  message (fanned out per device like text), and downloaded bytes are
  decrypted and decoded for display.
- Safety numbers: the conversation lists one 60-digit fingerprint per active
  peer device, each can be marked verified (persisted with the device state),
  and a changed device set pauses sending until the user approves it.
- Device enrollment approval: the first device of an account is approved on
  registration; any later device starts pending and is invisible to peers (no
  directory entry, no bundles) until an existing approved device signs
  `chummatag-device-approval:v1:<user>:<device>:<identity_key>` with its
  Ed25519 key. The server verifies the signature against the approver's stored
  signing key, so a stolen bearer token alone cannot enroll a device that
  receives plaintext. Revocation stays durable and identity/signing keys never
  rotate.
- Device identity history: every registered identity key is recorded in
  `messaging.device_identity_history`.
- Key transparency: an append-only, hash-chained log records every device
  identity event (register, approve, revoke) and the head is signed with an
  Ed25519 checkpoint key, served at `GET /v1/chat/transparency/checkpoint`
  and `/v1/chat/transparency/users/{id}`. A client that pinned an older
  checkpoint can verify that later history extends it, so a backend that
  rewrites or substitutes identity keys is detectable. Client-side
  verification and independent monitors are not wired yet.
- Approval PIN: a 6-12 digit PIN, stored only as an Argon2id hash, can approve
  a new device when no approved device is reachable. Setting or changing it
  requires a signature from an approved device (or the current PIN), so a
  stolen token cannot replace it; five wrong attempts lock it for 15 minutes.
- Several Olm sessions are kept per peer identity, so crossed pre-key messages
  no longer discard a working ratchet.
- The plaintext cache is bounded and stored with the device state (protected by
  the platform credential store), so history survives a restart without ever
  being decrypted twice.
- Secure backup and recovery: the device identity (Olm account and sessions,
  device id, peer device keys, verified identities) can be exported to a file
  encrypted with a user passphrase and restored on the same account. The key
  is derived with Argon2id; the payload is encrypted with ChaCha20-Poly1305
  and stored in a versioned JSON envelope (random salt and nonce, associated
  data binding the format). The backup restores the identity itself, so the
  file and its passphrase must be kept secret.

## Not implemented yet (blocking an E2EE claim)

- Independent cryptographic review.

Until that is done, the messaging MVP is **not** declared end-to-end
encrypted.

## Current limits

- A sender's own other devices do not get a copy: envelopes are encrypted only
  for the peer's active devices, so messages sent from one of your devices are
  not readable on your other devices.
- First contact with a peer is trust-on-first-use: the initial device set is
  pinned silently. A device added later must be approved before anything is
  sent to it.
- Device directories are a snapshot from the last conversation open; a device
  added afterwards is included on the next open, which then claims a bundle and
  raises the approval prompt.
- Approving a second device needs an existing approved device to run the app,
  or the approval PIN. The PIN can only be set from an approved device, so a
  user who loses every approved device and the PIN cannot approve a new one
  (restoring an encrypted backup on the old identity still works).
- The mobile app does not consume the chat WebSocket, so device approval is
  discovered when the device list is loaded (Profile tab), not pushed live.
- Legacy devices registered before approval existed have no signing key until
  they run the app once; they cannot approve new devices before that.

## Threat model

Protected against: the API gateway, chat service, PostgreSQL, Supabase, DB
administrators, push providers and the admin dashboard reading message
contents.

Not protected: metadata (who talks to whom, when, message sizes), a
compromised recipient device, or a malicious client that voluntarily submits
its own plaintext (for example through a user-initiated report).

## Key management rules

- Private keys never leave the device; they are never sent to Axum, Supabase or
  any log. The only exception is a backup file the user explicitly exports,
  which is encrypted with their passphrase and stays under their control.
- Keys are generated with a cryptographically secure RNG inside `vodozemac`.
- No key material is hardcoded.
- Logs must never contain plaintext, keys, session secrets or decrypted
  attachments.

## Moderation under E2EE

There is no server-side decryption fallback. Abuse handling relies on
user-initiated reports where the reporting device deliberately attaches the
selected message and its evidence; authorized moderators review only what the
user chose to submit. Automated scanning of private conversations is not
performed.

## Testing

- Protocol-level tests use `vodozemac` on the host: two accounts, a pre-key
  message, a reply, out-of-order and tampered ciphertext rejection.
- Official Olm test vectors are not yet wired in; `vodozemac`'s own test suite
  covers protocol vectors upstream. A device-level interoperability test on
  real Android hardware is still required.
