-- Exponential backoff between push delivery attempts. A failed event is not
-- retried until its next attempt is due; unregistered tokens are revoked
-- instead of retried.

ALTER TABLE outbox_events ADD COLUMN next_attempt_at TIMESTAMPTZ;
CREATE INDEX outbox_events_due_idx ON outbox_events (next_attempt_at)
    WHERE processed_at IS NULL;
