-- Least-privilege schema grants for the per-service database roles.
--
-- Run after migrations, as the database owner:
--   docker exec -i chummatag-postgres psql -U chummatag -d chummatag \
--       < infrastructure/postgres/service_grants.sql
--
-- Each service gets full access to the schema it owns and read-only access to
-- the schemas it must consult. `ALTER DEFAULT PRIVILEGES` keeps future tables
-- covered; the owning role is the one that runs migrations (`chummatag` in
-- development - adjust in production).
--
-- This file is idempotent.

GRANT CONNECT ON DATABASE chummatag TO
    chummatag_identity, chummatag_profile, chummatag_discovery, chummatag_matching,
    chummatag_chat, chummatag_trust_safety, chummatag_notification, chummatag_admin;

-- Shared authentication lookup: every service validates bearer tokens
-- against the identity schema (sessions), so each non-identity role gets
-- read-only access there. Only identity-service can write it.
GRANT USAGE ON SCHEMA identity TO
    chummatag_profile, chummatag_discovery, chummatag_matching, chummatag_chat,
    chummatag_trust_safety, chummatag_notification, chummatag_admin;
GRANT SELECT ON ALL TABLES IN SCHEMA identity TO
    chummatag_profile, chummatag_discovery, chummatag_matching, chummatag_chat,
    chummatag_trust_safety, chummatag_notification, chummatag_admin;
ALTER DEFAULT PRIVILEGES FOR ROLE chummatag IN SCHEMA identity
    GRANT SELECT ON TABLES TO
        chummatag_profile, chummatag_discovery, chummatag_matching, chummatag_chat,
        chummatag_trust_safety, chummatag_notification, chummatag_admin;

-- Identity: owns identity.
GRANT USAGE ON SCHEMA identity TO chummatag_identity;
GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA identity TO chummatag_identity;
GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA identity TO chummatag_identity;
ALTER DEFAULT PRIVILEGES FOR ROLE chummatag IN SCHEMA identity
    GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO chummatag_identity;

-- Profile: owns profiles.
GRANT USAGE ON SCHEMA profiles TO chummatag_profile;
GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA profiles TO chummatag_profile;
GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA profiles TO chummatag_profile;
ALTER DEFAULT PRIVILEGES FOR ROLE chummatag IN SCHEMA profiles
    GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO chummatag_profile;

-- Discovery: owns discovery, reads identity.
GRANT USAGE ON SCHEMA discovery, identity TO chummatag_discovery;
GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA discovery TO chummatag_discovery;
GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA discovery TO chummatag_discovery;
GRANT SELECT ON ALL TABLES IN SCHEMA identity TO chummatag_discovery;
ALTER DEFAULT PRIVILEGES FOR ROLE chummatag IN SCHEMA discovery
    GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO chummatag_discovery;
ALTER DEFAULT PRIVILEGES FOR ROLE chummatag IN SCHEMA identity
    GRANT SELECT ON TABLES TO chummatag_discovery;

-- Matching: owns matching, reads discovery, identity and profiles.
GRANT USAGE ON SCHEMA matching, discovery, identity, profiles TO chummatag_matching;
GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA matching TO chummatag_matching;
GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA matching TO chummatag_matching;
GRANT SELECT ON ALL TABLES IN SCHEMA discovery TO chummatag_matching;
GRANT SELECT ON ALL TABLES IN SCHEMA identity TO chummatag_matching;
GRANT SELECT ON ALL TABLES IN SCHEMA profiles TO chummatag_matching;
ALTER DEFAULT PRIVILEGES FOR ROLE chummatag IN SCHEMA matching
    GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO chummatag_matching;
ALTER DEFAULT PRIVILEGES FOR ROLE chummatag IN SCHEMA discovery
    GRANT SELECT ON TABLES TO chummatag_matching;
ALTER DEFAULT PRIVILEGES FOR ROLE chummatag IN SCHEMA identity
    GRANT SELECT ON TABLES TO chummatag_matching;
ALTER DEFAULT PRIVILEGES FOR ROLE chummatag IN SCHEMA profiles
    GRANT SELECT ON TABLES TO chummatag_matching;

-- Chat: owns messaging, reads blocks, identity (auth) and the match row it
-- validates before opening a conversation.
GRANT USAGE ON SCHEMA messaging, trust_safety, matching TO chummatag_chat;
GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA messaging TO chummatag_chat;
GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA messaging TO chummatag_chat;
GRANT SELECT ON ALL TABLES IN SCHEMA trust_safety TO chummatag_chat;
-- Only the match table: chat must not read anything else from matching.
GRANT SELECT ON matching.matches TO chummatag_chat;
ALTER DEFAULT PRIVILEGES FOR ROLE chummatag IN SCHEMA messaging
    GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO chummatag_chat;
ALTER DEFAULT PRIVILEGES FOR ROLE chummatag IN SCHEMA trust_safety
    GRANT SELECT ON TABLES TO chummatag_chat;

-- Trust & safety: owns trust_safety, reads identity.
GRANT USAGE ON SCHEMA trust_safety, identity TO chummatag_trust_safety;
GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA trust_safety TO chummatag_trust_safety;
GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA trust_safety TO chummatag_trust_safety;
GRANT SELECT ON ALL TABLES IN SCHEMA identity TO chummatag_trust_safety;
ALTER DEFAULT PRIVILEGES FOR ROLE chummatag IN SCHEMA trust_safety
    GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO chummatag_trust_safety;
ALTER DEFAULT PRIVILEGES FOR ROLE chummatag IN SCHEMA identity
    GRANT SELECT ON TABLES TO chummatag_trust_safety;

-- Notification: owns notifications.
GRANT USAGE ON SCHEMA notifications TO chummatag_notification;
GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA notifications TO chummatag_notification;
GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA notifications TO chummatag_notification;
ALTER DEFAULT PRIVILEGES FOR ROLE chummatag IN SCHEMA notifications
    GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO chummatag_notification;

-- Admin: owns platform operator tables, reads identity.
GRANT USAGE ON SCHEMA platform, identity TO chummatag_admin;
GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA platform TO chummatag_admin;
GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA platform TO chummatag_admin;
GRANT SELECT ON ALL TABLES IN SCHEMA identity TO chummatag_admin;
ALTER DEFAULT PRIVILEGES FOR ROLE chummatag IN SCHEMA platform
    GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO chummatag_admin;
ALTER DEFAULT PRIVILEGES FOR ROLE chummatag IN SCHEMA identity
    GRANT SELECT ON TABLES TO chummatag_admin;
