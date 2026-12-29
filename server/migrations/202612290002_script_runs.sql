-- Runs of library scripts. A secret parameter keeps only its name here.
CREATE TABLE midas.script_runs (
    tenant_id uuid NOT NULL,
    id uuid NOT NULL,
    device_id uuid NOT NULL,
    script_id uuid NOT NULL,
    version integer NOT NULL,
    operator_id uuid REFERENCES midas.operators(id) ON DELETE SET NULL,
    parameters jsonb NOT NULL CHECK (jsonb_typeof(parameters) = 'array'),
    -- The account the agent named; empty until it answered.
    identity text NOT NULL DEFAULT '' CHECK (length(identity) <= 128),
    status text NOT NULL DEFAULT 'pending' CHECK (status IN
        ('pending', 'running', 'exited', 'timed_out', 'cancelled', 'refused', 'lost')),
    reason text CHECK (reason ~ '^[a-z_]{1,32}$'),
    exit_code integer,
    output text NOT NULL DEFAULT '' CHECK (octet_length(output) <= 4194304),
    errors text NOT NULL DEFAULT '' CHECK (octet_length(errors) <= 4194304),
    truncated boolean NOT NULL DEFAULT false,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    started_at timestamptz,
    finished_at timestamptz,
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, device_id) REFERENCES midas.devices(tenant_id, id),
    FOREIGN KEY (tenant_id, script_id, version)
        REFERENCES midas.script_versions(tenant_id, script_id, version)
);
CREATE INDEX script_runs_device ON midas.script_runs (tenant_id, device_id, created_at DESC);
ALTER TABLE midas.script_runs ENABLE ROW LEVEL SECURITY;
ALTER TABLE midas.script_runs FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON midas.script_runs
    USING (tenant_id = midas.current_tenant()) WITH CHECK (tenant_id = midas.current_tenant());
GRANT SELECT, INSERT, UPDATE ON midas.script_runs TO midas_runtime;
