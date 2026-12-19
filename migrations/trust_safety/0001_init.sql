-- trust_safety schema: blocks, reports, restrictions, appeals, settings.

CREATE TABLE blocks (
    id         UUID PRIMARY KEY,
    blocker_id UUID NOT NULL,
    blocked_id UUID NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (blocker_id, blocked_id),
    CHECK (blocker_id <> blocked_id)
);
CREATE INDEX blocks_blocked_idx ON blocks (blocked_id);

CREATE TABLE reports (
    id              UUID PRIMARY KEY,
    reporter_id     UUID NOT NULL,
    target_user_id  UUID NOT NULL,
    conversation_id UUID,
    category        TEXT NOT NULL,
    details         TEXT CHECK (details IS NULL OR char_length(details) <= 2000),
    status          TEXT NOT NULL DEFAULT 'open'
                    CHECK (status IN ('open','in_review','resolved','dismissed','escalated')),
    resolution      TEXT,
    resolver_id     UUID,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    resolved_at     TIMESTAMPTZ,
    CHECK (reporter_id <> target_user_id)
);
CREATE INDEX reports_status_idx ON reports (status, created_at);
CREATE INDEX reports_target_idx ON reports (target_user_id, created_at DESC);

CREATE TABLE restrictions (
    id         UUID PRIMARY KEY,
    user_id    UUID NOT NULL,
    action     TEXT NOT NULL CHECK (action IN
               ('warn','restrict_matching','restrict_messaging','suspend','ban')),
    reason     TEXT NOT NULL,
    created_by UUID NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at TIMESTAMPTZ,
    revoked_at TIMESTAMPTZ
);
CREATE INDEX restrictions_user_active_idx ON restrictions (user_id)
    WHERE revoked_at IS NULL;

CREATE TABLE appeals (
    id              UUID PRIMARY KEY,
    restriction_id  UUID NOT NULL REFERENCES restrictions(id) ON DELETE CASCADE,
    user_id         UUID NOT NULL,
    explanation     TEXT NOT NULL CHECK (char_length(explanation) BETWEEN 1 AND 4000),
    status          TEXT NOT NULL DEFAULT 'open'
                    CHECK (status IN ('open','accepted','rejected')),
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    resolved_at     TIMESTAMPTZ,
    resolver_id     UUID
);

CREATE TABLE safety_settings (
    user_id                  UUID PRIMARY KEY,
    require_mutual_interests BOOLEAN NOT NULL DEFAULT FALSE,
    paused_matching          BOOLEAN NOT NULL DEFAULT FALSE,
    updated_at               TIMESTAMPTZ NOT NULL DEFAULT now()
);
