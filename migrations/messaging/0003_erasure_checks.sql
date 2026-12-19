-- Erasure support: a purged (soft-deleted) message may have an empty body and
-- no attachment, while live messages keep their shape guarantees.
ALTER TABLE messages DROP CONSTRAINT messages_check;
ALTER TABLE messages DROP CONSTRAINT messages_check1;
ALTER TABLE messages
    ADD CONSTRAINT messages_live_body_check
        CHECK (deleted_at IS NOT NULL OR kind <> 'text' OR char_length(body) > 0);
ALTER TABLE messages
    ADD CONSTRAINT messages_live_image_check
        CHECK (deleted_at IS NOT NULL OR kind <> 'image' OR attachment_id IS NOT NULL);
