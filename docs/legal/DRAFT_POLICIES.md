# Draft Policies

> **DRAFT FOR COUNSEL REVIEW.** Placeholders in `[BRACKETS]` must be completed
> and every clause reviewed by qualified Indian legal counsel before
> publication. These drafts describe how the product actually works today;
> where a capability does not exist, the draft must not promise it.

---

## Terms of Service

**ChummaTag** is operated by [LEGAL ENTITY], [ADDRESS] ("we").

1. **Eligibility.** You must be 18 or older. The public stranger-discovery
   experience is restricted to adults; accounts that do not pass age assurance
   cannot use it.
2. **Your account.** You are responsible for activity on your account and for
   keeping your device secure. You may delete your account in the app at any
   time.
3. **Acceptable use.** You agree to the Community Guidelines. Harassment,
   threats, stalking, sexual exploitation, non-consensual intimate imagery,
   doxxing, fraud, impersonation and attempts to evade blocks are prohibited.
4. **Encryption.** Private messages are end-to-end encrypted between devices.
   We cannot read them and cannot restore them if you lose your device and
   recovery material. See the E2EE Notice.
5. **Moderation.** We may warn, restrict, suspend or terminate accounts based
   on reports and human review. You may appeal. We do not automatically
   declare anyone guilty based solely on an allegation.
6. **Law enforcement.** We respond to lawful, verified requests as described
   in the Law Enforcement Request Policy.
7. **Grievances.** Contact [GRIEVANCE OFFICER CONTACT]. Statutory timelines per
   applicable rules, once verified by counsel.
8. **Liability, governing law and disputes.** [TO BE DRAFTED BY COUNSEL -
   Indian law, jurisdiction, consumer protections.]

---

## Privacy Policy

1. **What we collect.** Phone number (to sign you in), birthdate (age check,
   never shown), profile you create, interests, anonymous encounter tokens,
   blocks/reports, device push tokens, and minimal technical logs.
2. **What we do not collect.** Precise location is never stored or shared.
   Encounter discovery uses rotating anonymous Bluetooth tokens that cannot be
   linked to you by other users.
3. **Messages.** Private messages are end-to-end encrypted. We store
   ciphertext, not plaintext. Metadata (who, when, size) remains visible to the
   service.
4. **Why we process data.** To provide the service, keep people safe, meet
   legal obligations.
5. **Sharing.** Only with service providers necessary to run the product, on
   lawful request, or with your direction. We do not sell personal data.
6. **Your rights.** Access, correction, consent withdrawal, export, deletion
   and support requests via [CONTACT]. Account deletion removes your data
   except what must be retained for legal, safety or preservation reasons.
7. **Retention.** [PER-COUNSEL: periods per data class.]
8. **Security.** Encryption in transit and at rest, hashed session tokens,
   least-privilege access, audited privileged actions. No system is perfectly
   secure; see the Data Breach Response Plan.
9. **Children.** The service is for adults only.
10. **Grievance and regulator.** [GRIEVANCE OFFICER CONTACT]; details per the
    DPDP Act and IT Rules as verified by counsel.

---

## Community Guidelines

- Be decent. No harassment, stalking, threats, hate speech or unwanted sexual
  content.
- Consent matters. Do not pressure, blackmail or dox anyone.
- No impersonation, fake accounts, scams or fraud.
- No non-consensual intimate imagery. This is a critical matter and may be
  reported to authorities.
- Blocks are final. Trying to contact someone after a block is a violation.
- No sexual content involving minors, ever.
- Report instead of retaliating. Reports are confidential and good-faith
  reporters are protected.

Enforcement ranges from warnings to permanent termination; critical incidents
receive immediate protective restrictions and urgent human review.

---

## Safety Policy

- Discovery is opt-in per session and can be stopped instantly; blocks are
  enforced server-side across discovery, matching and messaging.
- Reports are triaged by severity (low/medium/high/critical) and reviewed by
  trained moderators; critical reports are prioritized.
- Emergency help in the app lists official India channels (112, 1930, 181,
  cybercrime.gov.in). ChummaTag does not dispatch emergency services.
- Evidence is only what a user deliberately selects, decrypts locally and
  consents to share. Moderators cannot read unsubmitted conversations.
- Every privileged action is audited; evidence access is logged.
- Appeals are reviewed by someone other than the original decision-maker
  [PROCESS TO BE FORMALIZED].

---

## E2EE Notice

- Private messages use the Olm double ratchet (vodozemac). Only your device
  and your peer's devices hold the keys.
- We cannot read your messages, and we cannot recover them if keys are lost.
- This build does **not** provide post-quantum protection, and does not yet
  implement multi-device support, encrypted attachments or secure backup -
  see `docs/E2EE.md` for the exact status.
- Metadata (participants, timing, sizes) is not encrypted.
- If you report a message, your device may decrypt the specific selected
  messages and share them with moderators only after you confirm a clear
  disclosure.

---

## Evidence Policy

- Evidence is submitted only by the reporting user for their own report, with
  explicit consent.
- Each submission is hashed (SHA-256), timestamped by the server, stored in a
  restricted directory and recorded with a chain-of-custody event.
- Access is limited to authorized Trust & Safety roles and every access is
  logged.
- Evidence is never modified. Exports must preserve hashes [EXPORT PROCEDURE
  TO BE IMPLEMENTED].
- Retention: [PER-COUNSEL], except where a legal hold applies.
- Originals and user-submitted decrypted evidence are stored separately from
  protocol ciphertext.

---

## Grievance Policy

- Grievance Officer: [NAME], [EMAIL], [ADDRESS], [HOURS].
- Submit complaints about content, account actions, privacy or policy via
  [CHANNEL].
- Acknowledgement and resolution timelines: per applicable Indian rules as
  verified by counsel; configure in the product before claiming compliance.
- Appeals against moderation decisions follow the appeal process in the app.
- If unresolved, you may escalate to the appropriate regulator or court.

---

## Law Enforcement Request Policy

- Requests must come from a verified authority through [DESIGNATED CHANNEL].
- We verify authority, scope and legal basis, and record each request with a
  case reference and approval trail before any disclosure.
- We disclose only what is legally required and available (for example
  account metadata). We cannot disclose message plaintext - we do not have it.
- Emergency requests involving imminent risk are escalated per
  [EMERGENCY PROCEDURE - COUNSEL TO DEFINE].
- Requesters are notified of rejection or partial disclosure.
- We publish transparency statistics [PROCESS TO BE IMPLEMENTED].

---

## Data Breach Response Plan

1. **Detect** via monitoring, dependency scanning, reports or service health.
2. **Contain**: revoke sessions and internal tokens, isolate affected
   services, disable compromised accounts.
3. **Assess**: what data classes were affected (ciphertext vs metadata vs
   credentials), who is affected, whether keys were exposed.
4. **Notify**: per applicable Indian requirements (verify current CERT-In
   directions and DPDP obligations with counsel) and inform affected users
   without undue delay.
5. **Remediate** and verify.
6. **Post-incident review** with a written record kept in the incident log.

Contacts and statutory deadlines: [TO BE COMPLETED WITH COUNSEL].
