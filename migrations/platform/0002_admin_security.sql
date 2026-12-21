-- admin security: TOTP replay prevention and MFA recovery tracking.

ALTER TABLE admin_accounts ADD COLUMN mfa_last_used_step BIGINT;
ALTER TABLE admin_accounts ADD COLUMN mfa_reset_at TIMESTAMPTZ;

-- Failed login attempts are rate-limited per client address as well as per
-- account, so credential stuffing across many accounts is bounded.
CREATE TABLE admin_login_attempts (
    id          UUID PRIMARY KEY,
    client_ip   TEXT NOT NULL,
    email_hash  TEXT NOT NULL,
    succeeded   BOOLEAN NOT NULL,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX admin_login_attempts_ip_idx ON admin_login_attempts (client_ip, created_at DESC);
CREATE INDEX admin_login_attempts_created_idx ON admin_login_attempts (created_at DESC);
