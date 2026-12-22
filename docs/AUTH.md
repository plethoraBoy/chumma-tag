# Authentication

## One token flow

ChummaTag has exactly one access-token dialect in every environment:

- The **identity service** is the only issuer. It signs HS256 JWTs with
  `JWT_SECRET`, `iss = JWT_ISSUER`, `aud = JWT_AUDIENCE`, and the claims
  `sub` (user id), `sid` (session id), `roles`, `iat`, `exp`, `jti`.
- Every service validates with the same pinned rules: algorithm HS256,
  issuer, audience, expiry (30 s leeway), and required `exp`, `iss`, `aud`,
  `sub` claims.
- `require_auth` additionally checks the session row: a revoked session or a
  suspended/banned/deleted account is rejected on every request, so a stolen
  access token dies with the session rather than living out its TTL.
- The admin console uses a separate opaque session cookie
  (`chummatag_admin`, HttpOnly, SameSite=Lax, Secure in production) with its own
  audience and CSRF token; it does not share the mobile token.

There is no second token dialect: an earlier Supabase-JWT validation path was
removed because it could not interoperate with locally issued tokens (Supabase
tokens carry no `sid`) and no client used it. If an external identity provider
is ever added, it must be integrated at the identity edge (exchange for an
identity-issued session), never by mixing validators.

## Internal service authentication

The services talk to each other over internal routes that the gateway never
exposes. There is no single shared internal token:

- Each calling service has its own credential,
  `INTERNAL_CREDENTIAL_<SERVICE>` (for example
  `INTERNAL_CREDENTIAL_CHAT_SERVICE`). It sends it in the `x-internal-token`
  header, which the gateway strips from every inbound request.
- Each receiving service holds a code-defined ACL of caller to allowed
  scopes, and every group of internal routes declares the scope it requires.
  A valid credential without the scope gets `403`; an unknown or missing
  credential gets `401`.
- Credentials are compared in constant time against every configured caller
  (no early exit), and duplicate caller names or duplicate tokens are refused
  when the credential set is built.

| Receiver | Accepted callers and scopes |
|---|---|
| identity | discovery `identity:status:read`; admin `identity:status:read`, `identity:status:write` |
| profile | matching `profile:read`, `profile:social:write`; chat `profile:read`; discovery `profile:read`, `profile:preferences:read`; identity `profile:purge` |
| discovery | matching `discovery:pair:read`; identity `discovery:purge` |
| matching | trust-safety `matching:block:write`; identity `matching:purge` |
| chat | matching `chat:conversation:write`; trust-safety `chat:members:read`; identity `chat:purge` |
| trust-safety | admin `trust:moderation`; identity `trust:purge` |
| notification | matching `notification:send`; identity `notification:purge` |

Development falls back to a distinct per-caller placeholder so local services
still authenticate each other. Production requires strong, distinct values:
`Settings::validate` rejects placeholders, values under 32 characters and
credentials reused across callers. In a real deployment each service should
receive only its own credential plus the credentials of the callers it accepts
(managed by the secrets manager, see `docs/SECURITY_SPEC_GAP.md`). Rotating a
credential means updating the caller and every receiver that accepts it.

## Admin MFA recovery

There is deliberately no in-console recovery: an admin who cannot produce a
TOTP code cannot be vouched for by the console. An operator with database
access runs the offline command from the deployment host:

```sh
admin-service reset-mfa --email admin@chummatag.com --yes
```

It rotates the TOTP secret, clears the failed-attempt lockout, revokes every
session of that admin and writes an `admin.mfa.reset` audit entry (actor
`offline-cli`). The new secret and an `otpauth://` URL are printed once to
stdout: enroll them in the authenticator immediately and never paste them into
logs or tickets. `--yes` is required because the admin's sessions are revoked.

## `AUTH_MODE` selects OTP delivery only

| Value | Meaning |
|---|---|
| `local` | Development provider: the code is logged, and echoed in the response only when `APP_ENV=development`. |
| `sms` | Real SMS delivery via `SMS_PROVIDER` (`twilio` in production). |

Production requires `AUTH_MODE=sms`, a real `SMS_PROVIDER` with credentials, and
rejects `DEV_OTP_CODE` at startup (`Settings::validate`).

## OTP lifecycle

- Six-digit codes from the OS RNG, stored only as a peppered hash
  (`OTP_PEPPER`, independent from `JWT_SECRET` in production).
- 10-minute expiry, at most 5 verification attempts per code.
- Request limits: 3 per 10 minutes and 8 per hour per phone number, plus
  10 per 10 minutes and 30 per hour per client address (the `x-client-ip`
  header, set by the gateway after stripping client-supplied values).
- Verification runs in one transaction: the newest live code row is locked
  (`FOR UPDATE`), one attempt is consumed atomically, the hash is compared in
  constant time, and the code is marked consumed only on success. Concurrent
  verifications cannot both succeed, and the attempt cap cannot be raced.
- Account creation/session creation/refresh-token issuance happen in the same
  transaction, so a code can never be consumed without a session or vice versa.

## Refresh-token rotation

- 256-bit random tokens, stored only as SHA-256 hashes.
- Rotation is a single transaction: the presented token is atomically claimed
  (`UPDATE ... WHERE revoked_at IS NULL RETURNING`), a replacement is inserted,
  and the old row records `replaced_by`.
- Replaying an already-rotated token revokes the whole session and records a
  `refresh_token.reuse_detected` event in `identity.auth_events`.
- Logout and session revocation revoke every refresh token of the session and
  are audited.

## Admin authentication

- Argon2id password hashes.
- TOTP MFA; a code is single-use (`mfa_last_used_step` is advanced atomically,
  so a replayed code is rejected), with a 5-attempt lockout and per-address
  throttling.
- CSRF synchronizer tokens on every state-changing form.
- All login outcomes and moderation actions are written to
  `platform.audit_logs`; failed logins store only a hash of the attempted
  address.

## Production startup rails

`Settings::validate` refuses to start a production process with: local OTP
delivery, the log SMS provider, missing provider credentials, weak or
placeholder `JWT_SECRET` / `OTP_PEPPER`, a weak, placeholder or reused
internal service credential, a pepper equal to the JWT secret, a development
admin password or MFA seed, `DEV_OTP_CODE`, `SEED_DEV_DATA`, or the
development database password.
Unknown `APP_ENV`, `AUTH_MODE` or `SMS_PROVIDER` values are startup errors, not
silent fallbacks.
