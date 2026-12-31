-- A device that is only there while somebody is helped: a program without installation.
ALTER TABLE midas.devices ADD COLUMN quick boolean NOT NULL DEFAULT false;

CREATE TABLE midas.quick_requests (
    id uuid PRIMARY KEY,
    -- Of what the user reads out; short, so it only says which program is meant and grants nothing.
    code_digest bytea NOT NULL UNIQUE CHECK (octet_length(code_digest) = 32),
    -- Of what only the program knows.
    digest bytea NOT NULL CHECK (octet_length(digest) = 32),
    -- Of the network it was asked from.
    source_digest bytea NOT NULL CHECK (octet_length(source_digest) = 32),
    csr bytea NOT NULL CHECK (octet_length(csr) BETWEEN 64 AND 4096),
    name text NOT NULL CHECK (length(btrim(name)) BETWEEN 1 AND 200),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    expires_at timestamptz NOT NULL
);
CREATE INDEX quick_requests_source ON midas.quick_requests (source_digest);
GRANT SELECT, INSERT, DELETE ON midas.quick_requests TO midas_runtime;
