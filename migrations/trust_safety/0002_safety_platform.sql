-- Safety platform: triage severity, evidence with integrity hashes and
-- access logs, legal holds and authority requests.

ALTER TABLE reports ADD COLUMN severity TEXT NOT NULL DEFAULT 'low'
    CHECK (severity IN ('low','medium','high','critical'));
CREATE INDEX reports_severity_idx ON reports (severity, created_at)
    WHERE status IN ('open','escalated','in_review');

-- Evidence is only ever user-submitted (the reporting client decrypts the
-- selected messages locally after an explicit consent step). Files live on
-- restricted storage; this table keeps metadata, the SHA-256 integrity hash
-- and the chain of custody.
CREATE TABLE report_evidence (
    id             UUID PRIMARY KEY,
    report_id      UUID NOT NULL REFERENCES reports(id) ON DELETE CASCADE,
    submitted_by   UUID NOT NULL,
    mime           TEXT NOT NULL,
    size_bytes     BIGINT NOT NULL CHECK (size_bytes > 0 AND size_bytes <= 10485760),
    sha256         TEXT NOT NULL,
    storage_path   TEXT NOT NULL,
    consent_shared BOOLEAN NOT NULL,
    created_at     TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX report_evidence_report_idx ON report_evidence (report_id);

CREATE TABLE evidence_access_logs (
    id          UUID PRIMARY KEY,
    evidence_id UUID NOT NULL REFERENCES report_evidence(id) ON DELETE CASCADE,
    actor_id    UUID NOT NULL,
    action      TEXT NOT NULL CHECK (action IN ('submitted','viewed','exported','preserved','deleted')),
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX evidence_access_evidence_idx ON evidence_access_logs (evidence_id, created_at);

CREATE TABLE legal_holds (
    id             UUID PRIMARY KEY,
    user_id        UUID NOT NULL,
    reason         TEXT NOT NULL,
    case_reference TEXT,
    created_by     UUID NOT NULL,
    created_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    released_at    TIMESTAMPTZ,
    released_by    UUID
);
CREATE INDEX legal_holds_user_idx ON legal_holds (user_id) WHERE released_at IS NULL;

CREATE TABLE law_enforcement_requests (
    id          UUID PRIMARY KEY,
    authority   TEXT NOT NULL,
    reference   TEXT NOT NULL UNIQUE,
    scope       TEXT NOT NULL,
    status      TEXT NOT NULL DEFAULT 'received'
                CHECK (status IN ('received','verified','approved','disclosed','rejected','closed')),
    legal_basis TEXT,
    notes       TEXT,
    received_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX law_enforcement_requests_status_idx
    ON law_enforcement_requests (status, received_at);
