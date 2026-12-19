-- Idempotency keys so retried internal notify calls never duplicate inbox
-- entries or push events.
ALTER TABLE notifications ADD COLUMN idempotency_key TEXT;
CREATE UNIQUE INDEX notifications_idempotency_idx
    ON notifications (idempotency_key) WHERE idempotency_key IS NOT NULL;

ALTER TABLE outbox_events ADD COLUMN idempotency_key TEXT;
CREATE UNIQUE INDEX notifications_outbox_idempotency_idx
    ON outbox_events (idempotency_key) WHERE idempotency_key IS NOT NULL;
