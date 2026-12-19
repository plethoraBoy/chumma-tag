-- Runs only on first initialization of the data volume.
-- Least privilege: the application role owns the app database; no service
-- connects as the PostgreSQL superuser.
--
-- One login role per service, so a compromised service cannot read another
-- service's schema. Schema privileges are granted by
-- `infrastructure/postgres/service_grants.sql` after migrations.
-- These are development passwords; production manages roles and credentials
-- through its secrets manager, never a SQL file.
DO $$
DECLARE
    r record;
BEGIN
    FOR r IN
        SELECT * FROM (VALUES
            ('chummatag_app',          'chummatag_app_dev_password'),
            ('chummatag_identity',     'chummatag_identity_dev_password'),
            ('chummatag_profile',      'chummatag_profile_dev_password'),
            ('chummatag_discovery',    'chummatag_discovery_dev_password'),
            ('chummatag_matching',     'chummatag_matching_dev_password'),
            ('chummatag_chat',         'chummatag_chat_dev_password'),
            ('chummatag_trust_safety', 'chummatag_trust_safety_dev_password'),
            ('chummatag_notification', 'chummatag_notification_dev_password'),
            ('chummatag_admin',        'chummatag_admin_dev_password')
        ) AS roles(name, password)
    LOOP
        IF NOT EXISTS (SELECT FROM pg_roles WHERE rolname = r.name) THEN
            EXECUTE format('CREATE ROLE %I LOGIN PASSWORD %L', r.name, r.password);
        END IF;
    END LOOP;
END $$;

GRANT CONNECT ON DATABASE chummatag TO chummatag_app;
