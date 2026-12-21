-- One-to-one integrity enforced by the database itself, not only by handlers.
--
-- ChummaTag has no group conversations: every conversation has exactly two
-- owners, and the participant rows may only ever be those two people. A person
-- may have several devices, but devices are never participants.

-- 1. Distinct owners (user_a < user_b already implies it; explicit is safer).
ALTER TABLE conversations
    ADD CONSTRAINT conversations_distinct_owners CHECK (user_a <> user_b);

-- 2. At most one active conversation per pair, independent of match_id.
CREATE UNIQUE INDEX conversations_active_pair_idx
    ON conversations (user_a, user_b) WHERE status = 'active';

-- 3. Ownership is immutable: a conversation cannot be repointed at other people.
CREATE FUNCTION conversations_immutable_owners() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.user_a <> OLD.user_a OR NEW.user_b <> OLD.user_b
       OR NEW.match_id <> OLD.match_id THEN
        RAISE EXCEPTION 'conversation % owners and match are immutable', OLD.id;
    END IF;
    RETURN NEW;
END
$$;
CREATE TRIGGER conversations_immutable_owners
    BEFORE UPDATE ON messaging.conversations
    FOR EACH ROW EXECUTE FUNCTION conversations_immutable_owners();

-- 4. A participant must be one of the two owners, and at most two rows fit.
CREATE FUNCTION conversation_participants_guard() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    owner_a UUID;
    owner_b UUID;
    existing INT;
BEGIN
    SELECT user_a, user_b INTO owner_a, owner_b
      FROM messaging.conversations WHERE id = NEW.conversation_id;
    IF owner_a IS NULL THEN
        RAISE EXCEPTION 'conversation % does not exist', NEW.conversation_id;
    END IF;
    IF NEW.user_id <> owner_a AND NEW.user_id <> owner_b THEN
        RAISE EXCEPTION 'user % is not an owner of conversation %',
            NEW.user_id, NEW.conversation_id;
    END IF;
    IF TG_OP = 'INSERT' THEN
        SELECT count(*) INTO existing
          FROM messaging.conversation_participants
         WHERE conversation_id = NEW.conversation_id;
        IF existing >= 2 THEN
            RAISE EXCEPTION 'conversation % can have at most two participants',
                NEW.conversation_id;
        END IF;
    END IF;
    RETURN NEW;
END
$$;
CREATE TRIGGER conversation_participants_guard
    BEFORE INSERT OR UPDATE ON conversation_participants
    FOR EACH ROW EXECUTE FUNCTION conversation_participants_guard();

-- 5. Exactly two participants, checked at commit so the creation transaction
--    can insert the conversation and both participant rows in any order.
CREATE FUNCTION conversation_exactly_two_participants() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    cid UUID;
    total INT;
BEGIN
    cid := COALESCE(NEW.conversation_id, OLD.conversation_id);
    SELECT count(*) INTO total
      FROM messaging.conversation_participants WHERE conversation_id = cid;
    IF total <> 2 THEN
        RAISE EXCEPTION 'conversation % must have exactly two participants (has %)',
            cid, total;
    END IF;
    RETURN NULL;
END
$$;

CREATE CONSTRAINT TRIGGER conversation_participants_exactly_two
    AFTER INSERT OR UPDATE OR DELETE ON messaging.conversation_participants
    DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW EXECUTE FUNCTION conversation_exactly_two_participants();

-- A brand-new conversation must also end its transaction with two participants.
CREATE FUNCTION conversation_new_has_participants() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    total INT;
BEGIN
    SELECT count(*) INTO total
      FROM messaging.conversation_participants WHERE conversation_id = NEW.id;
    IF total <> 2 THEN
        RAISE EXCEPTION 'conversation % must be created with exactly two participants (has %)',
            NEW.id, total;
    END IF;
    RETURN NULL;
END
$$;
CREATE CONSTRAINT TRIGGER conversation_new_has_participants
    AFTER INSERT ON messaging.conversations
    DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW EXECUTE FUNCTION conversation_new_has_participants();

-- 6. Messages and attachments can only come from one of the two owners.
CREATE FUNCTION messages_sender_guard() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    owner_a UUID;
    owner_b UUID;
BEGIN
    SELECT user_a, user_b INTO owner_a, owner_b
      FROM messaging.conversations WHERE id = NEW.conversation_id;
    IF NEW.sender_id <> owner_a AND NEW.sender_id <> owner_b THEN
        RAISE EXCEPTION 'sender % is not a participant of conversation %',
            NEW.sender_id, NEW.conversation_id;
    END IF;
    RETURN NEW;
END
$$;
CREATE TRIGGER messages_sender_guard
    BEFORE INSERT OR UPDATE OF sender_id, conversation_id ON messaging.messages
    FOR EACH ROW EXECUTE FUNCTION messages_sender_guard();

CREATE FUNCTION attachments_uploader_guard() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    owner_a UUID;
    owner_b UUID;
BEGIN
    SELECT user_a, user_b INTO owner_a, owner_b
      FROM messaging.conversations WHERE id = NEW.conversation_id;
    IF NEW.uploader_id <> owner_a AND NEW.uploader_id <> owner_b THEN
        RAISE EXCEPTION 'uploader % is not a participant of conversation %',
            NEW.uploader_id, NEW.conversation_id;
    END IF;
    RETURN NEW;
END
$$;
CREATE TRIGGER attachments_uploader_guard
    BEFORE INSERT OR UPDATE OF uploader_id, conversation_id ON messaging.attachments
    FOR EACH ROW EXECUTE FUNCTION attachments_uploader_guard();
