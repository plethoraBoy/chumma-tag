# Privacy, Deletion and Retention Policy

How ChummaTag erases a person's data, what it deliberately retains, and why.

## Deletion flow

1. `DELETE /v1/auth/account` (confirmation `DELETE`) creates a durable
   `identity.deletion_jobs` record with one `deletion_tasks` row per service.
2. In the same transaction: every device session and refresh token is revoked,
   pending OTPs for the number are deleted, and the account row is deactivated
   and de-identified.
3. Each service's internal purge endpoint (`DELETE /internal/users/{id}/data`)
   performs its own erasure. A task is acknowledged only on an HTTP success.
4. The identity worker retries failed tasks with exponential backoff (capped at
   one hour) for as long as the job is unfinished. Completion is only recorded
   after every service acknowledged, and only then is the identity row deleted.
5. The job keeps no person-to-job mapping after completion (`subject_id` is
   nulled); the client polls `GET /v1/auth/deletion/{job_id}` with the one-time
   `x-deletion-token` shown at request time. Completed records expire after 30
   days.

## Service-by-service erasure map

| Service | Deleted on account deletion |
|---|---|
| identity | sessions, refresh tokens, OTP requests for the number, consent records, user row (cascades); `auth_events.user_id` is anonymized |
| profiles | profile row, interests, preferences, badges, quests, collectibles, avatar files on disk |
| discovery | encounter sessions (cascading rotating tokens), encounter pairs |
| matching | tag requests, matches, queued outbox events that reference the person |
| messaging | message envelopes, message content/ciphertext/type/device, attachments rows and files, device identities (cascading prekeys and envelopes), identity-key history, participant state; conversations are closed |
| trust_safety | appeals, restrictions, reports, evidence rows and evidence files, blocks (both directions), safety settings |
| notifications | device tokens, preferences, inbox entries, queued outbox entries that reference the person |
| platform (admin) | not erased: administrative audit records (see below) |

## Deliberate retention exceptions

| Record | Why retained | Identifiability | Access | Expiry |
|---|---|---|---|---|
| `platform.audit_logs` and `platform.admin_login_attempts` | Security and legal accountability for administrative actions | User ids/emails may appear in admin actions; login attempts store only a hash of the attempted address | Admin console, RBAC, audited | To be defined with the legal calendar; currently unbounded (see gap below) |
| `messaging.device_key_log` | Append-only hash-chained key-transparency log: deleting entries would let a server silently rewrite key history, defeating its purpose | Pseudonymous UUIDs and public keys only; no phone, profile or name | Via transparency API | Unbounded by design |
| Shared conversation skeleton | The other participant's own chat history stays coherent: the deleted person's messages are erased (content, ciphertext, envelopes, device keys) and the conversation is closed | A pseudonymous UUID remains in `conversations`/`messages.sender_id`; no account, profile, phone or key behind it is reachable | Only the peer, through their own history | Until the peer deletes their copy |
| Evidence under an active legal hold | Required for a legitimate safety or legal investigation | Minimal, restricted | Authorized moderation roles, access logged | Legal-hold release |

## Known limitations (honestly disclosed)

- **Backups.** The repository contains no backup system. Any production
  backup must be encrypted, access-restricted and short-lived; restoring one
  must re-apply deletions before the system serves traffic. Completed deletion
  jobs are non-identifying, so a restore needs a separately held tombstone
  (for example an HMAC of the subject id under a secret key). This is not yet
  implemented.
- **Other participant's device.** Content already decrypted and stored by the
  other person's device cannot be removed remotely. Deleting the account
  revokes keys and erases server-side content; it cannot unsee what was
  delivered.
- **Third-party infrastructure logs.** Provider-level retention (SMS, push)
  is governed by the provider and must be verified per deployment; it cannot
  be erased from this codebase.
- **Legal records.** Retention of audit records is not yet bounded by a
  documented schedule; the compliance calendar in `docs/legal/` is the
  reference to finish it.
