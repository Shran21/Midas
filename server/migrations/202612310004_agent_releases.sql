-- Releases of the agent as their publisher signed them, and how far each may spread.
CREATE TABLE midas.agent_releases (
    version text PRIMARY KEY CHECK (version ~ '^[0-9]{1,3}\.[0-9]{1,3}\.[0-9]{1,5}$'),
    -- The same three numbers, to compare.
    rank integer[] NOT NULL UNIQUE CHECK (cardinality(rank) = 3),
    release text NOT NULL CHECK (octet_length(release) <= 65536),
    signature text NOT NULL CHECK (octet_length(signature) <= 128),
    stage text NOT NULL DEFAULT 'uploading'
        CHECK (stage IN ('uploading', 'ready', 'test', 'pilot', 'all', 'stopped')),
    -- Empty when an administrator stopped it.
    stopped_reason text CHECK (stopped_reason ~ '^[a-z_]{1,32}$'),
    created_by uuid NOT NULL REFERENCES midas.operators(id),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    changed_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE TABLE midas.agent_release_files (
    version text NOT NULL REFERENCES midas.agent_releases(version),
    platform text NOT NULL,
    name text NOT NULL,
    size bigint NOT NULL CHECK (size > 0),
    sha256 bytea NOT NULL CHECK (octet_length(sha256) = 32),
    ready boolean NOT NULL DEFAULT false,
    PRIMARY KEY (version, platform)
);
CREATE INDEX agent_release_files_digest ON midas.agent_release_files (sha256);

-- One attempt of a device with a release. Whether a release goes on is decided over all
-- customers, so this has only identifiers and no row-level security.
CREATE TABLE midas.agent_updates (
    tenant_id uuid NOT NULL,
    device_id uuid NOT NULL,
    version text NOT NULL REFERENCES midas.agent_releases(version),
    from_version text NOT NULL,
    status text NOT NULL DEFAULT 'offered'
        CHECK (status IN ('offered', 'installing', 'done', 'refused', 'returned', 'failed')),
    reason text CHECK (reason ~ '^[a-z_]{1,32}$'),
    offered_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    changed_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, device_id, version),
    FOREIGN KEY (tenant_id, device_id) REFERENCES midas.devices(tenant_id, id)
);
CREATE INDEX agent_updates_release ON midas.agent_updates (version, status);

-- What the agent said of itself when it last connected.
ALTER TABLE midas.devices
    ADD COLUMN agent_version text CHECK (length(agent_version) <= 64),
    ADD COLUMN agent_package text CHECK (length(agent_package) <= 32);

GRANT SELECT, INSERT, UPDATE (stage, stopped_reason, changed_at) ON midas.agent_releases TO midas_runtime;
GRANT SELECT, INSERT, UPDATE (ready) ON midas.agent_release_files TO midas_runtime;
-- An offer nobody took up is taken back, so that it can be made again.
GRANT SELECT, INSERT, DELETE, UPDATE (status, reason, changed_at) ON midas.agent_updates TO midas_runtime;
