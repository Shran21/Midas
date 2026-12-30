-- How the last backup went, for the panel. midas-setup makes the backups, outside the server.
CREATE TABLE midas.backup_state (
    single boolean PRIMARY KEY DEFAULT true CHECK (single),
    configured_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    attempted_at timestamptz,
    succeeded_at timestamptz,
    bytes bigint CHECK (bytes >= 0),
    error text CHECK (length(error) <= 500),
    -- Kept by the server: revoked credentials that are not noted beside the backups yet, and why.
    owed integer NOT NULL DEFAULT 0 CHECK (owed >= 0),
    owed_error text CHECK (owed_error ~ '^[a-z_0-9]{1,40}$')
);
GRANT SELECT, UPDATE (owed, owed_error) ON midas.backup_state TO midas_runtime;

-- Every return to a backup. The audit checkpoints made after it tell of another past.
CREATE TABLE midas.restorations (
    restored_at timestamptz PRIMARY KEY DEFAULT clock_timestamp(),
    backup_at timestamptz NOT NULL,
    -- The last checkpoint the backup knew, and a number nobody can have used after it.
    last_checkpoint bigint NOT NULL CHECK (last_checkpoint >= 0),
    next_checkpoint bigint NOT NULL,
    CHECK (next_checkpoint > last_checkpoint)
);
GRANT SELECT ON midas.restorations TO midas_runtime;
