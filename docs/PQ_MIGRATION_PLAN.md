# Post-Quantum Migration Plan

Status: **evaluation complete, integration blocked on a reviewed implementation.**
No post-quantum claim is made anywhere in ChummaTag today.

## 1. Current state and risk

ChummaTag's 1:1 messaging uses Olm (`vodozemac` 0.12): X3DH over Curve25519
and Ed25519 signatures, a Double Ratchet, AES-256-CBC + HMAC-SHA-256. All of it
is classical. A quantum computer running Shor's algorithm would break both the
key agreement and the signatures.

The relevant risk today is **harvest now, decrypt later**: recorded ciphertext
and the initial handshake could be decrypted by a future quantum attacker.
Olm's ratchet gives forward secrecy against future key compromise, but not
against a quantum break of X25519 itself.

## 2. What post-quantum protection would and would not cover

Three separate properties, to be documented separately (never merged into one
"PQ secure" claim):

| Property | Mechanism | Status after a future PQXDH integration |
|---|---|---|
| Key establishment (confidentiality) | X25519 + ML-KEM hybrid secret | Post-quantum, if the hybrid KDF is the reviewed one |
| Message encryption / ratchet | Double Ratchet (X25519 DHs) | Classical unless a PQ ratchet (SPQR-like) is added |
| Authentication (identity) | Ed25519 signatures | **Classical** - PQXDH itself states authentication is not quantum-secure |

The Signal PQXDH specification says exactly this: it protects against passive
harvest-now-decrypt-later attacks, not active quantum attackers. A PQ
signature scheme (ML-DSA, FIPS 204) would be needed for the authentication
layer, and no Olm-compatible design exists for that today.

## 3. Options evaluated (December 2026)

### A. Wait for upstream `vodozemac` PQXDH - recommended

Matrix's PQXDH pull request (matrix-org/vodozemac#120) has been an early
draft since January 2024. The maintainers state it is on hold, waiting on
funding and ideally an independent audit. Matrix spec issue #2491 (Dec 2026)
proposes PQXDH for Olm, and #2495 a PQ ratchet, but there is no specification
or date.

Pros: same audited library and API we already use; no protocol invention;
our pickled state keeps working. Cons: no timeline; we cannot plan a date.

### B. Adopt `libsignal`

Signal's library has real PQXDH (Kyber-1024 today, ML-KEM-1024 behind a
feature flag) and the SPQR post-quantum ratchet (ML-KEM-768) in its Rust
protocol crate, plus libcrux-based ML-KEM.

Pros: the most mature PQ messaging stack. Cons: **AGPL-3.0** licensing (a
serious constraint for a proprietary app), no stable public Rust API (the
supported interfaces are the Java/Swift/Node bridges), and replacing Olm
means replacing the entire session, storage and envelope layer. This is a
product/legal decision, not just a technical one.

### C. OpenMLS with PQ ciphersuites

Only relevant for group messaging (Phase 6), and its ML-KEM/X-Wing
ciphersuites are behind feature flags on draft IETF code points that changed
between 0.9 and 0.10. Not a 1:1 solution.

### D. Compose ML-KEM around Olm ourselves (HKDF the KEM secret into the Olm
root key) - **rejected**

This is exactly what the project rules forbid: inventing a cryptographic
protocol. There is no published security proof for such a composition, it
would be unauditable, and it would silently diverge from PQXDH. Several
third-party projects do this; we will not.

## 4. Decision

Stay classical, document the limit, and adopt PQXDH only when a reviewed
implementation lands for the library we use (Option A), unless Option B is
chosen as a deliberate product decision (license + rewrite).

No code is written for PQ until that decision. This document is the plan the
specification asks for.

## 5. Migration steps when a reviewed PQXDH is available

1. Pin the reviewed `vodozemac` release and record its audit status.
2. Add PQ prekey generation and upload (new key type in the device upload and
   the peer bundle); keep the classical keys.
3. Extend the device registration contract with the PQ prekey and its
   signature; server stores public PQ prekeys only.
4. Version the pre-key message so a downgrade to classical-only is rejected
   once both sides advertise PQ support (downgrade protection is mandatory).
5. Mix both secrets through the protocol-defined KDF - never our own.
6. Keep the safety numbers and device approval flow; extend the fingerprint to
   cover PQ keys when upstream defines how.
7. Add PQ test vectors and interoperability tests with a second
   implementation.
8. Only then update `docs/E2EE.md`, the UI claims and this plan, stating
   separately: PQ key establishment yes/no, PQ ratchet yes/no, PQ
   authentication yes/no.

## 6. Interim mitigations (classical, implementable now)

- Keep message retention short where the product allows: ciphertext that no
  longer exists cannot be harvested.
- Rotate sessions regularly (a new handshake limits what one harvested
  handshake exposes).
- Keep attachments encrypted per file with keys delivered inside the session.
- Track upstream: vodozemac#120, matrix-spec#2491, matrix-spec#2495.

## 7. Triggers to revisit

- A `vodozemac` release ships PQXDH (or any PQ Olm ratchet).
- NIST/industry guidance raises the recommended PQ transition date.
- Group messaging (MLS) is started - evaluate PQ ciphersuites then, together.
