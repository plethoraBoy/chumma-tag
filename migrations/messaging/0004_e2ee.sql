-- End-to-end encryption: device identities, one-time prekey distribution and
-- ciphertext message storage. The server only ever sees public keys and
-- opaque ciphertext; private keys and session state stay on devices.

CREATE TABLE device_identities (
    device_id    UUID PRIMARY KEY,
    user_id      UUID NOT NULL,
    identity_key TEXT NOT NULL,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    revoked_at   TIMESTAMPTZ
);
CREATE INDEX device_identities_user_idx ON device_identities (user_id)
    WHERE revoked_at IS NULL;

CREATE TABLE one_time_keys (
    id         UUID PRIMARY KEY,
    device_id  UUID NOT NULL REFERENCES device_identities(device_id) ON DELETE CASCADE,
    key_id     TEXT NOT NULL,
    public_key TEXT NOT NULL,
    claimed_by UUID,
    claimed_at TIMESTAMPTZ,
    UNIQUE (device_id, key_id)
);
CREATE INDEX one_time_keys_free_idx ON one_time_keys (device_id)
    WHERE claimed_at IS NULL;

-- A message row may now carry an opaque Olm ciphertext instead of plaintext.
-- `message_type` is 'pre_key' or 'normal'; `sender_device_id` names the
-- sending device. Legacy plaintext rows keep `body`; new encrypted rows store
-- an empty body, so the server never persists message plaintext again.
ALTER TABLE messages ADD COLUMN ciphertext TEXT;
ALTER TABLE messages ADD COLUMN message_type TEXT
    CHECK (message_type IS NULL OR message_type IN ('pre_key', 'normal'));
ALTER TABLE messages ADD COLUMN sender_device_id UUID;
CREATE INDEX messages_encrypted_idx ON messages (conversation_id)
    WHERE ciphertext IS NOT NULL;
