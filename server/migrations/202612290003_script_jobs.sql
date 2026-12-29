-- A script version for chosen devices at a time, once or repeatedly. Each occurrence gives every
-- device one run, which waits for the device until it expires.
CREATE TABLE midas.script_jobs (
    tenant_id uuid NOT NULL REFERENCES midas.tenants(id),
    id uuid NOT NULL,
    script_id uuid NOT NULL,
    version integer NOT NULL,
    parameters jsonb NOT NULL CHECK (jsonb_typeof(parameters) = 'array'),
    operator_id uuid NOT NULL REFERENCES midas.operators(id),
    starts_at timestamptz NOT NULL,
    -- Repeats at the same local time in this zone.
    every text NOT NULL CHECK (every IN ('once', 'day', 'week')),
    zone text NOT NULL CHECK (length(zone) BETWEEN 1 AND 64),
    window_seconds integer NOT NULL CHECK (window_seconds BETWEEN 300 AND 604800),
    -- The next occurrence; empty when none is left.
    next_at timestamptz,
    cancelled_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    CHECK (every <> 'day' OR window_seconds <= 86400),
    CHECK (cancelled_at IS NULL OR next_at IS NULL),
    FOREIGN KEY (tenant_id, script_id, version)
        REFERENCES midas.script_versions(tenant_id, script_id, version)
);
CREATE TABLE midas.script_job_devices (
    tenant_id uuid NOT NULL,
    job_id uuid NOT NULL,
    device_id uuid NOT NULL,
    PRIMARY KEY (tenant_id, job_id, device_id),
    FOREIGN KEY (tenant_id, job_id) REFERENCES midas.script_jobs(tenant_id, id),
    FOREIGN KEY (tenant_id, device_id) REFERENCES midas.devices(tenant_id, id)
);
ALTER TABLE midas.script_jobs ENABLE ROW LEVEL SECURITY;
ALTER TABLE midas.script_jobs FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON midas.script_jobs
    USING (tenant_id = midas.current_tenant()) WITH CHECK (tenant_id = midas.current_tenant());
ALTER TABLE midas.script_job_devices ENABLE ROW LEVEL SECURITY;
ALTER TABLE midas.script_job_devices FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON midas.script_job_devices
    USING (tenant_id = midas.current_tenant()) WITH CHECK (tenant_id = midas.current_tenant());
GRANT SELECT, INSERT, UPDATE (next_at, cancelled_at) ON midas.script_jobs TO midas_runtime;
GRANT SELECT, INSERT ON midas.script_job_devices TO midas_runtime;

ALTER TABLE midas.script_runs
    ADD COLUMN job_id uuid,
    ADD COLUMN due_at timestamptz,
    ADD COLUMN expires_at timestamptz,
    -- False while the agent may still tell how a lost run ended.
    ADD COLUMN settled boolean NOT NULL DEFAULT true,
    ADD FOREIGN KEY (tenant_id, job_id) REFERENCES midas.script_jobs(tenant_id, id),
    ADD CHECK ((job_id IS NULL) = (due_at IS NULL) AND (job_id IS NULL) = (expires_at IS NULL)),
    ADD UNIQUE (tenant_id, job_id, due_at, device_id),
    DROP CONSTRAINT script_runs_status_check,
    ADD CONSTRAINT script_runs_status_check CHECK (status IN
        ('waiting', 'pending', 'running', 'exited', 'timed_out', 'cancelled', 'refused', 'lost',
         'expired'));
CREATE INDEX script_runs_open ON midas.script_runs (tenant_id, device_id)
    WHERE status IN ('waiting', 'pending', 'running') OR NOT settled;
