-- Per-participant conversation state: deleting a conversation hides it for
-- one person without destroying the other person's history.
ALTER TABLE conversation_participants ADD COLUMN deleted_at TIMESTAMPTZ;
CREATE INDEX conversation_participants_visible_idx
    ON conversation_participants (user_id) WHERE deleted_at IS NULL;
