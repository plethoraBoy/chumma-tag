-- Device enrollment approval and identity history.
--
-- A new device for an account that already has an approved device starts
-- pending: peers cannot see it and no bundles are served for it until an
-- existing approved device signs an approval. The first device of an account
-- is approved on registration (there is nothing to approve it from).

ALTER TABLE device_identities ADD COLUMN signing_key TEXT;
ALTER TABLE device_identities ADD COLUMN approved_at TIMESTAMPTZ;
ALTER TABLE device_identities ADD COLUMN approved_by UUID;

-- Existing devices predate approval: treat them as approved.
UPDATE device_identities SET approved_at = created_at WHERE approved_at IS NULL;

CREATE INDEX device_identities_pending_idx ON device_identities (user_id)
    WHERE approved_at IS NULL AND revoked_at IS NULL;

-- Identity-key history: one row per key ever registered for a device. Key
-- rotation is rejected, so this normally holds a single row per device; it
-- keeps the record even if a device row is later removed.
CREATE TABLE device_identity_history (
    device_id    UUID NOT NULL,
    user_id      UUID NOT NULL,
    identity_key TEXT NOT NULL,
    signing_key  TEXT,
    recorded_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    reason       TEXT NOT NULL DEFAULT 'registered',
    PRIMARY KEY (device_id, identity_key)
);
CREATE INDEX device_identity_history_user_idx ON device_identity_history (user_id);
