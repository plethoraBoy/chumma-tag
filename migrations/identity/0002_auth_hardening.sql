-- auth hardening: IP-scoped OTP limits and security event audit.
--
-- auth_events deliberately has no foreign key to users: it must survive account
-- deletion long enough for security review, and the deletion workflow
-- anonymizes its user_id instead of cascading it away.

ALTER TABLE otp_requests ADD COLUMN requested_ip TEXT;
CREATE INDEX otp_requests_ip_created_idx
    ON otp_requests (requested_ip, created_at DESC)
    WHERE requested_ip IS NOT NULL;

CREATE TABLE auth_events (
    id         UUID PRIMARY KEY,
    user_id    UUID,
    event      TEXT NOT NULL,
    details    JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX auth_events_user_created_idx ON auth_events (user_id, created_at DESC);
CREATE INDEX auth_events_created_idx ON auth_events (created_at DESC);
