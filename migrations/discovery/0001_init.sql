-- discovery schema: Chumma Mode sessions, rotating anonymous tokens and
-- encounter pairs. No table in this schema stores locations.

CREATE TABLE encounter_sessions (
    id             UUID PRIMARY KEY,
    user_id        UUID NOT NULL,
    status         TEXT NOT NULL DEFAULT 'active'
                   CHECK (status IN ('active','paused','stopped')),
    started_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_heartbeat TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at     TIMESTAMPTZ NOT NULL,
    stopped_at     TIMESTAMPTZ
);
CREATE UNIQUE INDEX encounter_sessions_one_live_idx
    ON encounter_sessions (user_id) WHERE status IN ('active','paused');
CREATE INDEX encounter_sessions_expiry_idx ON encounter_sessions (expires_at)
    WHERE status IN ('active','paused');

CREATE TABLE rotating_encounter_tokens (
    id         UUID PRIMARY KEY,
    session_id UUID NOT NULL REFERENCES encounter_sessions(id) ON DELETE CASCADE,
    user_id    UUID NOT NULL,
    token_hash TEXT NOT NULL UNIQUE,
    epoch      BIGINT NOT NULL,
    expires_at TIMESTAMPTZ NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (session_id, epoch)
);
CREATE INDEX rotating_encounter_tokens_expiry_idx ON rotating_encounter_tokens (expires_at);

CREATE TABLE encounter_pairs (
    id             UUID PRIMARY KEY,
    card_id        UUID NOT NULL UNIQUE,
    user_a         UUID NOT NULL,
    user_b         UUID NOT NULL,
    session_a      UUID NOT NULL,
    session_b      UUID NOT NULL,
    detected_by_a  BOOLEAN NOT NULL DEFAULT FALSE,
    detected_by_b  BOOLEAN NOT NULL DEFAULT FALSE,
    status         TEXT NOT NULL DEFAULT 'pending_peer'
                   CHECK (status IN ('pending_peer','confirmed','expired','blocked')),
    created_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    confirmed_at   TIMESTAMPTZ,
    expires_at     TIMESTAMPTZ NOT NULL,
    CHECK (user_a < user_b)
);

-- Duplicate prevention: a pair of users can have at most one live encounter.
CREATE UNIQUE INDEX encounter_pairs_live_idx ON encounter_pairs (user_a, user_b)
    WHERE status IN ('pending_peer','confirmed');
CREATE INDEX encounter_pairs_user_a_idx ON encounter_pairs (user_a, created_at DESC);
CREATE INDEX encounter_pairs_user_b_idx ON encounter_pairs (user_b, created_at DESC);
CREATE INDEX encounter_pairs_expiry_idx ON encounter_pairs (expires_at)
    WHERE status IN ('pending_peer','confirmed');
