-- The BIGSERIAL sequence backing device_key_log.seq needs explicit grants
-- for the service role; table grants alone do not cover sequence access.
GRANT USAGE, SELECT, UPDATE ON SEQUENCE messaging.device_key_log_seq_seq TO chummatag_chat;
GRANT USAGE, SELECT ON SEQUENCE messaging.device_key_log_seq_seq TO chummatag;
