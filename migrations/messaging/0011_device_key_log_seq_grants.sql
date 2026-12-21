-- The BIGSERIAL sequence backing device_key_log.seq needs explicit grants
-- for the service role; table grants alone do not cover sequence access.
-- Roles are provisioned per environment (infrastructure/postgres), so only
-- grant to roles that exist: a clean CI database has none.
DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'chummatag_chat') THEN
        GRANT USAGE, SELECT, UPDATE ON SEQUENCE messaging.device_key_log_seq_seq TO chummatag_chat;
    END IF;
    IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'chummatag') THEN
        GRANT USAGE, SELECT ON SEQUENCE messaging.device_key_log_seq_seq TO chummatag;
    END IF;
END
$$;
