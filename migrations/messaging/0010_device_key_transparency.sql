-- Device key transparency: an append-only, hash-chained log of every
-- device identity event, so clients can detect a backend that silently
-- substitutes a user's identity key (docs/E2EE.md).
--
-- Each entry commits to the previous entry's hash, so any prefix of the log
-- verifies against a checkpoint a client pinned earlier. The checkpoint
-- (head seq + hash) is signed by the server's transparency key; clients pin
-- that public key out of band (a production build ships it).

CREATE TABLE device_key_log (
    seq          BIGSERIAL PRIMARY KEY,
    user_id      UUID NOT NULL,
    device_id    UUID NOT NULL,
    operation    TEXT NOT NULL CHECK (operation IN ('register', 'approve', 'revoke')),
    identity_key TEXT NOT NULL,
    signing_key  TEXT,
    recorded_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    prev_hash    BYTEA NOT NULL,
    entry_hash   BYTEA NOT NULL
);
CREATE INDEX device_key_log_user_idx ON device_key_log (user_id, seq);
