-- What runs by itself when an alert opens: one exact script version for a customer or a group,
-- with limits on how often. A rule never changes except for being turned off or removed.
CREATE TABLE midas.remediations (
    tenant_id uuid NOT NULL REFERENCES midas.tenants(id),
    id uuid NOT NULL,
    alert_kind text NOT NULL CHECK (alert_kind ~ '^health\.[a-z_]{1,32}$'),
    -- The least severity it answers.
    severity text NOT NULL CHECK (severity IN ('warning', 'critical')),
    level text NOT NULL CHECK (level IN ('tenant', 'group')),
    scope_id uuid NOT NULL,
    script_id uuid NOT NULL,
    version integer NOT NULL,
    parameters jsonb NOT NULL CHECK (jsonb_typeof(parameters) = 'array'),
    operator_id uuid NOT NULL REFERENCES midas.operators(id),
    -- How long the alert has to last first, how often it may run for one alert, how long the
    -- device is left alone afterwards, and on how many devices it may start within an hour.
    delay_seconds integer NOT NULL CHECK (delay_seconds BETWEEN 0 AND 86400),
    max_runs integer NOT NULL CHECK (max_runs BETWEEN 1 AND 5),
    pause_seconds integer NOT NULL CHECK (pause_seconds BETWEEN 600 AND 604800),
    hourly integer NOT NULL CHECK (hourly BETWEEN 1 AND 1000),
    outside_window boolean NOT NULL,
    enabled boolean NOT NULL DEFAULT true,
    removed_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    CHECK (level <> 'tenant' OR scope_id = tenant_id),
    CHECK (removed_at IS NULL OR NOT enabled),
    FOREIGN KEY (tenant_id, script_id, version)
        REFERENCES midas.script_versions(tenant_id, script_id, version)
);
ALTER TABLE midas.remediations ENABLE ROW LEVEL SECURITY;
ALTER TABLE midas.remediations FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON midas.remediations
    USING (tenant_id = midas.current_tenant()) WITH CHECK (tenant_id = midas.current_tenant());
GRANT SELECT, INSERT, UPDATE (enabled, removed_at) ON midas.remediations TO midas_runtime;

ALTER TABLE midas.script_runs
    ADD COLUMN remediation_id uuid,
    ADD COLUMN alert_id uuid,
    ADD COLUMN outside_window boolean NOT NULL DEFAULT false,
    ADD FOREIGN KEY (tenant_id, remediation_id) REFERENCES midas.remediations(tenant_id, id),
    ADD FOREIGN KEY (tenant_id, alert_id) REFERENCES midas.alerts(tenant_id, id),
    DROP CONSTRAINT script_runs_check,
    ADD CONSTRAINT script_runs_check CHECK (
        num_nonnulls(job_id, remediation_id) <= 1
        AND (remediation_id IS NULL) = (alert_id IS NULL)
        AND (num_nonnulls(job_id, remediation_id) = 0) = (due_at IS NULL)
        AND (due_at IS NULL) = (expires_at IS NULL));
CREATE INDEX script_runs_alert ON midas.script_runs (tenant_id, alert_id) WHERE alert_id IS NOT NULL;
