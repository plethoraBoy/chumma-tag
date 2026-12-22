-- Trusted contacts and safety check-ins.
--
-- A trusted contact is an external person (name + phone) the user nominates;
-- only the owner's account can read the row. A check-in is owned by one user
-- and tied to one conversation, with a server-computed deadline.

CREATE TABLE trusted_contacts (
    id         UUID PRIMARY KEY,
    user_id    UUID NOT NULL,
    name       TEXT NOT NULL CHECK (char_length(name) BETWEEN 1 AND 80),
    phone      TEXT NOT NULL CHECK (char_length(phone) BETWEEN 6 AND 24),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX trusted_contacts_user_idx ON trusted_contacts (user_id, created_at);

CREATE TABLE safety_checkins (
    id              UUID PRIMARY KEY,
    user_id         UUID NOT NULL,
    conversation_id UUID NOT NULL,
    note            TEXT CHECK (note IS NULL OR char_length(note) <= 500),
    expected_by     TIMESTAMPTZ NOT NULL,
    status          TEXT NOT NULL DEFAULT 'active'
                    CHECK (status IN ('active','safe','cancelled')),
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    resolved_at     TIMESTAMPTZ
);
CREATE INDEX safety_checkins_user_idx ON safety_checkins (user_id, created_at DESC);
-- One running check-in per chat: the card and any future alert must never be
-- ambiguous about which deadline applies.
CREATE UNIQUE INDEX safety_checkins_one_active_idx
    ON safety_checkins (user_id, conversation_id) WHERE status = 'active';
