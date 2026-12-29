-- When background work may run on the devices of a customer, a site or a group. A window is
-- inherited or replaced as a whole: its days, hours and time zone only make sense together.
CREATE TABLE midas.maintenance_windows (
    tenant_id uuid NOT NULL REFERENCES midas.tenants(id),
    level text NOT NULL CHECK (level IN ('tenant', 'site', 'group')),
    scope_id uuid NOT NULL,
    -- One bit for each day it opens on, Monday first.
    days integer NOT NULL CHECK (days BETWEEN 1 AND 127),
    start_minute integer NOT NULL CHECK (start_minute BETWEEN 0 AND 1439),
    duration_minutes integer NOT NULL CHECK (duration_minutes BETWEEN 30 AND 1440),
    zone text NOT NULL CHECK (length(zone) BETWEEN 1 AND 64),
    updated_by uuid NOT NULL,
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, level, scope_id),
    CHECK (level <> 'tenant' OR scope_id = tenant_id)
);
ALTER TABLE midas.maintenance_windows ENABLE ROW LEVEL SECURITY;
ALTER TABLE midas.maintenance_windows FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON midas.maintenance_windows
    USING (tenant_id = midas.current_tenant()) WITH CHECK (tenant_id = midas.current_tenant());
GRANT SELECT, INSERT, UPDATE, DELETE ON midas.maintenance_windows TO midas_runtime;
