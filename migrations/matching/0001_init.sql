-- matching schema: independent tag decisions and atomic mutual matches.

CREATE TABLE tag_requests (
    id         UUID PRIMARY KEY,
    pair_id    UUID NOT NULL,
    user_id    UUID NOT NULL,
    decision   TEXT NOT NULL CHECK (decision IN ('tag','skip')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (pair_id, user_id)
);
CREATE INDEX tag_requests_pair_idx ON tag_requests (pair_id);

CREATE TABLE matches (
    id          UUID PRIMARY KEY,
    pair_id     UUID NOT NULL UNIQUE,
    user_a      UUID NOT NULL,
    user_b      UUID NOT NULL,
    status      TEXT NOT NULL DEFAULT 'active'
                CHECK (status IN ('active','unmatched')),
    matched_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    revealed_at TIMESTAMPTZ,
    unmatched_at TIMESTAMPTZ,
    unmatched_by UUID,
    reason      TEXT,
    CHECK (user_a < user_b)
);
CREATE INDEX matches_user_a_idx ON matches (user_a);
CREATE INDEX matches_user_b_idx ON matches (user_b);
CREATE INDEX matches_active_idx ON matches (status) WHERE status = 'active';

CREATE TABLE outbox_events (
    id           UUID PRIMARY KEY,
    event_type   TEXT NOT NULL,
    payload      JSONB NOT NULL,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    processed_at TIMESTAMPTZ,
    attempts     INT NOT NULL DEFAULT 0,
    last_error   TEXT
);
CREATE INDEX outbox_events_pending_idx ON outbox_events (created_at)
    WHERE processed_at IS NULL;
