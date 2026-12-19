-- Approval PIN: an alternative way to approve a new device when none of the
-- account's approved devices is reachable. The PIN is only stored as an
-- Argon2id hash; repeated failures lock it temporarily.

CREATE TABLE device_approval_pins (
    user_id         UUID PRIMARY KEY,
    pin_hash        TEXT NOT NULL,
    failed_attempts INTEGER NOT NULL DEFAULT 0,
    locked_until    TIMESTAMPTZ,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at      TIMESTAMPTZ NOT NULL DEFAULT now()
);
