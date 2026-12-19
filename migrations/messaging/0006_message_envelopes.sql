-- Multi-device fan-out: one Olm ciphertext per recipient device. Olm sessions
-- are per device pair, so a single message row can no longer hold one
-- ciphertext for everyone.
CREATE TABLE message_envelopes (
    message_id          UUID NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    recipient_device_id UUID NOT NULL REFERENCES device_identities(device_id) ON DELETE CASCADE,
    ciphertext          TEXT NOT NULL,
    message_type        TEXT NOT NULL CHECK (message_type IN ('pre_key', 'normal')),
    PRIMARY KEY (message_id, recipient_device_id)
);
CREATE INDEX message_envelopes_device_idx ON message_envelopes (recipient_device_id);

-- A text message may now be empty on the row itself: its content lives in
-- envelopes (the handler still rejects empty messages without either).
ALTER TABLE messages DROP CONSTRAINT messages_live_body_check;
