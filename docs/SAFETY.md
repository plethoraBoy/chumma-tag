# Safety, Moderation and Legal Handling

Status: **foundation implemented, full safety platform not complete.** This
document states exactly what exists.

## Implemented

- **Blocks** (`trust_safety.blocks`): symmetric enforcement. Blocking closes
  active matches/conversations, hides matches and cards, and blocks Tag and
  messaging server-side. Discovery, matching and chat all check blocks in the
  database helper `chummatag_database::safety`.
- **Reports** (`trust_safety.reports`): category, free-text details, optional
  conversation reference, reporter/target, status workflow
  (`open → in_review → resolved | dismissed | escalated`), resolution notes,
  resolver, timestamps. Categories cover harassment, sexual harassment,
  stalking, threats, blackmail, impersonation, fake accounts, hate speech,
  physical threats, unwanted sexual content, NCII, doxxing, fraud, scams,
  repeated unwanted contact, circumvention of blocks, underage and other.
- **Severity triage**: deterministic mapping from category to
  low/medium/high/critical, stored with the report and used to order the queue.
  It is triage only: every enforcement decision is made by a human.
- **Reporter status view**: `GET /v1/safety/reports` returns only the
  reporter's own reports (category, severity, status, timestamps) - never
  moderation notes or evidence details.
- **Evidence**: user-submitted evidence for the reporter's own report requires
  explicit consent (`consent_shared: true`), is hashed with SHA-256, stored in
  a restricted directory, recorded in `report_evidence`, and every access
  event is written to `evidence_access_logs`. The server only receives what
  the user deliberately selected and decrypted locally.
- **Restrictions** (`trust_safety.restrictions`): warn, restrict matching,
  restrict messaging, suspend, ban - with reason, author, expiry and
  revocation. **Appeals** can be filed and resolved; accepting an appeal
  revokes the restriction.
- **Account status** (identity): admin-driven status changes; suspend/ban
  revokes all sessions.
- **Admin console**: TOTP login, lockout, RBAC roles (super admin,
  trust-safety admin, moderator, support agent, auditor), report queue with
  resolution + optional restriction, appeal queue, user pages, audit log.
- **Audit trail**: every privileged console action is written to
  `platform.audit_logs`.
- **Emergency screen** (mobile): official India numbers (112 emergency, 1930
  cybercrime, 181 women's helpline), the cybercrime portal address, immediate
  block/report shortcuts and explicit statements that ChummaTag does not
  dispatch police or monitor emergencies.
- **Erasure**: account deletion purges blocks, reports, restrictions, appeals
  and settings for the user across services.

## Schema prepared but not wired

- `legal_holds` and `law_enforcement_requests` tables exist. There is no API,
  workflow, verification, disclosure record or console page yet, so no legal
  disclosure can occur.
- No grievance officer records (`grievance_records`) or moderator-action
  tables beyond the generic audit log.
- No warning-notification templates beyond restriction notices.

## Not implemented

- Evidence review UI in the console, chain-of-custody views, retention jobs.
- Legal escalation workflow, authority verification, disclosure history.
- Automated ban-evasion detection (blocks are enforced, but repeated-account
  detection is manual).
- India-first statutory deadline tracking and grievance workflow.

## Principles enforced in code

- No automatic permanent ban from a single unverified report.
- Severity never bypasses human review.
- No server-side decryption of private messages exists, so moderation can
  only see evidence a user deliberately submits after consent.
- The reporter's identity is never exposed to the reported user.
- Nothing is fabricated: evidence hashes are computed from the submitted
  bytes, and timestamps come from the database.

## Required before calling the safety platform complete

1. Evidence review and legal modules in the console with access controls.
2. Grievance officer contact and statutory response deadlines (India).
3. Notification templates for warnings, suspensions and case updates.
4. Retention and legal-hold enforcement jobs.
5. Tests for evidence permissions, legal hold, ban evasion and appeal flows.
6. Review by qualified Indian legal counsel.
