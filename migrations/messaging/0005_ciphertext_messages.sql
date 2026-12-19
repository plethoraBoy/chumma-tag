-- Encrypted text messages carry no plaintext body: the live-message check
-- must accept a ciphertext-only message while still rejecting empty
-- plaintext messages.
ALTER TABLE messages DROP CONSTRAINT messages_live_body_check;
ALTER TABLE messages
    ADD CONSTRAINT messages_live_body_check
        CHECK (deleted_at IS NOT NULL
               OR ciphertext IS NOT NULL
               OR kind <> 'text'
               OR char_length(body) > 0);
