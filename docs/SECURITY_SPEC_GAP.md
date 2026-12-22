# Security Spec vs. Implementation

Status of the "maximum security" specification against the working tree.
Legend: **Done** - implemented and tested; **Partial** - some pieces exist;
**Not started** - nothing in the tree.

This is a self-assessment, not an audit. It inherits the caveat in
`docs/CRYPTO_REVIEW.md`: the independent third-party audit has not happened.

ChummaTag is a one-on-one app by design: one discovery card at a time, Tag or
Skip, one private chat, Block or move on. Group messaging (MLS) is out of
scope, so the group-communication requirements of the specification are
intentionally not implemented.

| Spec area | Status | What exists | What is missing |
|---|---|---|---|
| 1. Security objective | Partial | `docs/E2EE.md` states what is and is not protected; no absolute claims | Formal principle checklist |
| 2. Threat model | Partial | Short protected / not-protected list in `docs/E2EE.md` | Full model for all 14 listed threats, with tests per threat |
| 3. Protocols | Partial | Olm (X3DH + Double Ratchet, `vodozemac`), 1:1 only - group messaging is out of scope | PQXDH/ML-KEM, SPQR/triple ratchet |
| 4. Key management | Partial | Device identity, one-time keys, per-device sessions, per-attachment keys, backup keys; durable revocation; OTK replenishment; **second-device enrollment requires a signed approval from an existing approved device or the Argon2id-hashed approval PIN (lockout after 5 tries)**; identity-key history table | Key registry with classes/lifecycle docs, rotation policy docs, zeroization (`pickle_key` sits beside the pickle), recovery re-enrollment flow |
| 5. Independent boundaries | Partial | Nine services, gateway split, no server decryption path; **per-service database login roles with least-privilege schema grants** (`infrastructure/postgres/service_grants.sql`) and per-service `{SERVICE}_DATABASE_URL` config; chat-service verified running under its restricted role | Vault/KMS, network policy, workload identity; other services still run on the shared URL until each is verified |
| 6. Server key infrastructure | Partial | JWT and DB secrets from env; per-caller scoped internal service credentials with a caller-to-scope ACL (`crates/authentication/src/internal.rs`) | KMS/HSM/Vault, short-lived service credentials, rotation, emergency revocation |
| 7. Client security | Partial | OS credential store (Android Keystore / keychain), per-device identity, encrypted local state | Biometric lock, root/jailbreak signals, device-to-device linking |
| 8. Attachments | Done | Per-file ChaCha20-Poly1305 key delivered inside Olm payload; server stores opaque bytes; authenticated media route | Plaintext-preview metadata (thumbnails, filenames are inside the encrypted payload) |
| 9. DB/storage | Partial | Postgres only, ciphertext + public keys stored, no plaintext | Supabase production wiring, RLS review, DB audit logging, storage-key rotation |
| 10. Key transparency | Partial | Manual per-device safety numbers + pinned device set; **append-only hash-chained device key log with Ed25519-signed checkpoints** (`/v1/chat/transparency/*`), verified by an integration test | Client-side chain verification and pinning, independent monitors, QR verification |
| 11. Metadata/privacy | Partial | Opaque ids, no content logging, residual leakage documented | Padding, encrypted push, sealed sender, retention limits |
| 12. Backups | Done | Client-side Argon2id + ChaCha20-Poly1305, versioned manifest, passphrase-held key | Backup key rotation/revocation policy |
| 13. Supply chain | Partial | Pinned Rune revision, maintained `vodozemac`; `Cargo.lock` committed | Dependency inventory doc, `cargo audit` in CI, release signing |
| 14. Audits/testing | Partial | Protocol tests, negative-path service tests, crypto integration tests | Fuzzing, adversarial compromise simulations, **independent audits** |
| 15. Incident response | Not started | Device revocation and block/unblock APIs | Playbook, emergency rotation drills, user security notifications |
| 16. Documentation | Partial | `E2EE.md`, `CRYPTO_REVIEW.md`, `SAFETY.md`, `PQ_MIGRATION_PLAN.md`, `DESIGN.md` | Threat model, key hierarchy, lifecycle, enrollment spec, backup spec, revocation runbook, dependency inventory, audit reports, IR playbook |
| 17. Phases | Partial | Phases 2, 3, 4 and 7 done; 1 has a review doc; 6 (group MLS) is out of scope for a 1:1 app | Phases 5 (PQ, blocked upstream), 8 (isolation/transparency), 9 (audits) |
| 18. Acceptance criteria | Not met | Several criteria already hold (no server decryption key, per-device identity, revocation, FS/PCS via Olm, backup encryption) | PQ claims, key transparency, audits, HSM, tested recovery |

## Honest summary

- The **1:1 messaging core** is solid for what it is: Olm, no server-side
  decryption, device-bound envelopes, per-device safety numbers, encrypted
  attachments and backups.
- The **post-quantum, key-transparency and infrastructure-secrets** pillars of
  the spec do not exist in this codebase yet. Each is a large, distinct
  project, not a patch.
- The **independent audit** remains the gate before any production claim.

## Suggested order

1. Phase 5: evaluate PQXDH/ML-KEM integration; document the exact claim split
   (key establishment vs. authentication).
2. Phase 8: per-service DB roles for the remaining services, secrets manager,
   key transparency service.
3. Phase 9: audits and adversarial tests.
