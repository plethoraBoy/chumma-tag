# Validation

ChummaTag validates every input with one shared engine,
`crates/validation` (`chummatag-validation`). The Rust services and the Rune
mobile client depend on the same crate, so a field is checked identically
before and after it leaves the phone.

## Principles

- **Deterministic first.** Nothing in the engine calls a network or a model.
  AI-assisted review may add an advisory signal, but it can never authorize a
  financial, permission, authentication or security-sensitive operation, and
  it never replaces the rules here.
- **No meaning-changing rewrites.** A value is either trimmed (outer
  whitespace, collapsed spaces in single-line fields, canonical line endings)
  or rejected. We never strip characters and assume the result is safe.
- **Typed failures.** Every rejection carries a `ValidationCode` that reaches
  the API envelope unchanged (`validation.wrong_content_type`, ...), so the
  client can place the error on the right field.
- **Country is an input, not a guess.** The client sends the selected country
  (or dialling code); the server validates against it. Location detection may
  only prefill a default.

## Layout

| Module | Responsibility |
|---|---|
| `country` | ISO 3166-1 metadata: name, dialling code, currency, postal rule, plausible national-number length. One table used everywhere. |
| `phone` | Country-aware E.164 parsing, national trunk prefixes, shared dial codes, contact numbers without a known region. |
| `text` | Unicode inspection: scripts, controls, bidi overrides, zero-width characters, markup, URL/email/phone-like heuristics, emoji. |
| `classify` | Content classification: valid, wrong content, malformed, incomplete, nonsensical, potentially malicious, suspicious, business rule, needs verification. |
| `fields` | Field-purpose-aware validation (name, bio, message, report, appeal, note, device label, address), email, OTP, language tags, usernames, numeric codes, money. |
| `cross` | Rules across fields: age ranges, date ranges, country↔phone, country↔postal code, currency, confirmations, exclusive options, workflow transitions, password strength (new passwords only), secrets. |
| `media` | Magic-number sniffing (PNG/JPEG/WebP/GIF/PDF/text), declared-MIME matching, image dimension bounds, evidence validation. |
| `error` | Stable codes and the `ValidationIssue` type; `chummatag-common` maps it to `ApiError::Validation`. |

## Request boundary

Every service accepts JSON bodies through `ApiJson` (and the admin console
forms through `ApiForm`), so a malformed body, a missing field, an unsupported
content type or an oversized payload returns the same envelope as any handler
error, tagged with a `validation.*` code. Axum's plain-text rejections never
reach a client.

Body sizes are bounded deliberately: the gateway caps a proxied request at 16
MB (the largest documented payload is 10 MB of evidence, base64-encoded in
JSON), chat attachments at 8 MB, avatars at 4 MB and evidence at 16 MB
per-route. Everything else keeps Axum's 2 MB default, and every upload is
additionally bounded by its decoded-size check and quota.

## Adding a field

1. Decide its purpose. If it is prose, use `validate_text` with a
   `TextPurpose` and explicit `FieldLimits`. If it is structured, add a small
   named validator in `fields` (or `cross` when it needs two fields).
2. Validate on the client at the point of submission (`apps/mobile/rune/src`)
   and again in the service handler. Frontend validation is UX; the server
   check is the enforcement.
3. Add cases to `crates/validation/tests/validation_matrix.rs`: valid values
   in several languages, wrong content, malformed, boundary lengths, hostile
   payloads.
4. If the rule depends on a country, add it to the `country` table rather
   than a handler.

## Content expectations

- **Names** accept every script's letters, combining marks, spaces, `'`, `’`,
  `-`, `.`, `·`, `,`, and reject phone numbers, emails, URLs, digits-dominant
  strings, markup, bidi controls and controls.
- **Phones** reject letters, sentences, emails and URLs before looking at
  digits, then validate the dialling code and national length for the country.
- **Messages and bios** accept multilingual prose, emoji (including ZWJ
  sequences), punctuation and newlines; they reject NUL/C0 controls and bidi
  overrides. Markup is treated as text (output is escaped) except active
  payloads such as `<script>` or `javascript:`.
- **Uploads** must be what they claim: the magic numbers decide, not the
  filename or the declared MIME.

## Running the tests

```sh
cargo test -p chummatag-validation
cargo test --workspace --all-features   # needs PostgreSQL (and Redis for the gateway)
cargo test --manifest-path apps/mobile/rune/Cargo.toml
```

The validation crate has no database or network dependency, so its suite runs
anywhere.
