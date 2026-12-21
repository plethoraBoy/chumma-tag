-- Durable account-deletion orchestration.
--
-- The identity service coordinates; every other service still owns and
-- executes its own erasure through its internal purge endpoint. A job keeps
-- per-service acknowledgements so a partial failure is retried instead of
-- being reported as success.

CREATE TABLE deletion_jobs (
    id                UUID PRIMARY KEY,
    -- Nulled once the job completes: no permanent mapping between the deleted
    -- person and the job is kept.
    subject_id        UUID,
    -- One-time status secret, stored only as a hash. Rotated on a new request.
    status_token_hash TEXT NOT NULL,
    state             TEXT NOT NULL DEFAULT 'requested'
                      CHECK (state IN ('requested','access_revoked','erasure_in_progress',
                                       'verifying','completed','retry_required')),
    attempts          INT NOT NULL DEFAULT 0,
    last_error        TEXT,
    requested_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    next_attempt_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    completed_at      TIMESTAMPTZ
);
-- At most one in-flight deletion per subject.
CREATE UNIQUE INDEX deletion_jobs_one_active_per_subject_idx
    ON deletion_jobs (subject_id)
    WHERE completed_at IS NULL AND subject_id IS NOT NULL;
CREATE INDEX deletion_jobs_pending_idx ON deletion_jobs (next_attempt_at)
    WHERE completed_at IS NULL;
-- Completed records are non-identifying and expire.
CREATE INDEX deletion_jobs_completed_idx ON deletion_jobs (completed_at)
    WHERE completed_at IS NOT NULL;

CREATE TABLE deletion_tasks (
    job_id          UUID NOT NULL REFERENCES deletion_jobs(id) ON DELETE CASCADE,
    service         TEXT NOT NULL,
    state           TEXT NOT NULL DEFAULT 'pending'
                    CHECK (state IN ('pending','acknowledged','failed')),
    attempts        INT NOT NULL DEFAULT 0,
    last_error      TEXT,
    acknowledged_at TIMESTAMPTZ,
    PRIMARY KEY (job_id, service)
);
CREATE INDEX deletion_tasks_unfinished_idx ON deletion_tasks (job_id)
    WHERE state <> 'acknowledged';
