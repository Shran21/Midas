-- Updates the operating system of each device still misses, as its latest search found.
CREATE TABLE midas.device_patches (
    tenant_id uuid NOT NULL,
    device_id uuid NOT NULL,
    update_id uuid NOT NULL,
    revision integer NOT NULL,
    title text NOT NULL CHECK (length(title) <= 300),
    articles text[] NOT NULL,
    severity text NOT NULL CHECK (severity ~ '^[a-z]{0,16}$'),
    bytes bigint NOT NULL CHECK (bytes >= 0),
    restart text NOT NULL CHECK (restart IN ('unknown', 'never', 'possible', 'always')),
    -- Needs consent to its terms, or somebody at the device; neither is installed unattended.
    terms boolean NOT NULL,
    interactive boolean NOT NULL,
    first_seen_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, device_id, update_id, revision),
    FOREIGN KEY (tenant_id, device_id) REFERENCES midas.devices(tenant_id, id)
);
ALTER TABLE midas.devices
    ADD COLUMN patches_searched_at timestamptz,
    -- The system's error of the latest search, when that failed.
    ADD COLUMN patches_error integer;

-- An approval names one exact revision, for a group or the whole customer.
CREATE TABLE midas.patch_approvals (
    tenant_id uuid NOT NULL REFERENCES midas.tenants(id),
    update_id uuid NOT NULL,
    revision integer NOT NULL,
    level text NOT NULL CHECK (level IN ('tenant', 'group')),
    scope_id uuid NOT NULL,
    title text NOT NULL CHECK (length(title) <= 300),
    -- Workstations may restart in their window, after a warning, to finish it.
    restart boolean NOT NULL,
    approved_by uuid NOT NULL REFERENCES midas.operators(id),
    approved_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, update_id, revision, level, scope_id),
    CHECK (level <> 'tenant' OR scope_id = tenant_id)
);

CREATE TABLE midas.patch_runs (
    tenant_id uuid NOT NULL,
    id uuid NOT NULL,
    device_id uuid NOT NULL,
    status text NOT NULL DEFAULT 'waiting' CHECK (status IN
        ('waiting', 'pending', 'installing', 'restart', 'verifying', 'done', 'failed',
         'refused', 'cancelled')),
    reason text CHECK (reason ~ '^[a-z_]{1,32}$'),
    -- What was handed over: id, revision and title of each update; and the agent's results.
    items jsonb NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(items) = 'array'),
    results jsonb NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(results) = 'array'),
    error integer,
    operator_id uuid REFERENCES midas.operators(id),
    may_restart boolean NOT NULL DEFAULT false,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    -- When the agent finished installing; a later search confirms the result.
    installed_at timestamptz,
    finished_at timestamptz,
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, device_id) REFERENCES midas.devices(tenant_id, id)
);
CREATE INDEX patch_runs_device ON midas.patch_runs (tenant_id, device_id, created_at DESC);
CREATE UNIQUE INDEX patch_runs_open ON midas.patch_runs (tenant_id, device_id)
    WHERE status IN ('waiting', 'pending', 'installing', 'restart', 'verifying');

DO $$
DECLARE name text;
BEGIN
    FOREACH name IN ARRAY ARRAY['device_patches', 'patch_approvals', 'patch_runs'] LOOP
        EXECUTE format('ALTER TABLE midas.%I ENABLE ROW LEVEL SECURITY', name);
        EXECUTE format('ALTER TABLE midas.%I FORCE ROW LEVEL SECURITY', name);
        EXECUTE format('CREATE POLICY tenant_isolation ON midas.%I USING (tenant_id = midas.current_tenant()) WITH CHECK (tenant_id = midas.current_tenant())', name);
    END LOOP;
END $$;
GRANT SELECT, INSERT, UPDATE, DELETE ON midas.device_patches TO midas_runtime;
GRANT SELECT, INSERT, UPDATE, DELETE ON midas.patch_approvals TO midas_runtime;
GRANT SELECT, INSERT, UPDATE ON midas.patch_runs TO midas_runtime;
