-- Rotating anonymous tokens are derived deterministically per epoch from a
-- per-session secret: HMAC-SHA256(secret, epoch) truncated to 16 bytes.
-- The secret never leaves the server; only the derived token is advertised.
ALTER TABLE encounter_sessions ADD COLUMN secret TEXT NOT NULL DEFAULT '';
-- Existing rows (development only) get a placeholder; sessions always set a
-- fresh secret on creation.
ALTER TABLE encounter_sessions ALTER COLUMN secret DROP DEFAULT;
