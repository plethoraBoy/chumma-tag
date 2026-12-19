-- Multi-device messages keep their content in message_envelopes, which a
-- CHECK constraint cannot see. Track it on the row so the live-body invariant
-- is enforced by the database again.
ALTER TABLE messages ADD COLUMN has_envelopes BOOLEAN NOT NULL DEFAULT false;
ALTER TABLE messages
    ADD CONSTRAINT messages_live_body_check
        CHECK (deleted_at IS NOT NULL
               OR ciphertext IS NOT NULL
               OR has_envelopes
               OR kind <> 'text'
               OR char_length(body) > 0);

-- A device identity belongs to exactly one device: duplicated identity keys
-- would make peers' session maps ambiguous.
CREATE UNIQUE INDEX device_identities_identity_key_idx ON device_identities (identity_key);
