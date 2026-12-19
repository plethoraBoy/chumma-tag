-- messaging schema: conversations and messages.

CREATE TABLE conversations (
    id         UUID PRIMARY KEY,
    match_id   UUID NOT NULL UNIQUE,
    user_a     UUID NOT NULL,
    user_b     UUID NOT NULL,
    status     TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active','closed')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    closed_at  TIMESTAMPTZ,
    CHECK (user_a < user_b)
);
CREATE INDEX conversations_user_a_idx ON conversations (user_a);
CREATE INDEX conversations_user_b_idx ON conversations (user_b);

CREATE TABLE conversation_participants (
    conversation_id      UUID NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    user_id              UUID NOT NULL,
    last_read_message_id UUID,
    last_read_at         TIMESTAMPTZ,
    muted                BOOLEAN NOT NULL DEFAULT FALSE,
    created_at           TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (conversation_id, user_id)
);
CREATE INDEX conversation_participants_user_idx ON conversation_participants (user_id);

CREATE TABLE attachments (
    id              UUID PRIMARY KEY,
    conversation_id UUID NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    uploader_id     UUID NOT NULL,
    storage_path    TEXT NOT NULL,
    mime            TEXT NOT NULL,
    size_bytes      BIGINT NOT NULL CHECK (size_bytes > 0 AND size_bytes <= 10485760),
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE messages (
    id              UUID PRIMARY KEY,
    conversation_id UUID NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    sender_id       UUID NOT NULL,
    kind            TEXT NOT NULL CHECK (kind IN ('text','image')),
    body            TEXT NOT NULL DEFAULT '' CHECK (char_length(body) <= 4000),
    attachment_id   UUID REFERENCES attachments(id) ON DELETE SET NULL,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    delivered_at    TIMESTAMPTZ,
    read_at         TIMESTAMPTZ,
    deleted_at      TIMESTAMPTZ,
    CHECK (kind <> 'text' OR char_length(body) > 0),
    CHECK (kind <> 'image' OR attachment_id IS NOT NULL)
);
CREATE INDEX messages_conversation_idx ON messages (conversation_id, created_at DESC);
