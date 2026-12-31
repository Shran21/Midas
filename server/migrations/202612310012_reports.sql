INSERT INTO midas.permissions (name) VALUES ('report.read'), ('report.manage');
-- Built-in roles are immutable at runtime; the administrator role must still hold every permission.
ALTER TABLE midas.role_permissions DISABLE TRIGGER protect_builtin_permissions;
INSERT INTO midas.role_permissions (role_id, permission, effect)
    SELECT '00000000-0000-4000-8000-000000000001', name, 'allow' FROM midas.permissions
    WHERE name IN ('report.read', 'report.manage');
ALTER TABLE midas.role_permissions ENABLE TRIGGER protect_builtin_permissions;

CREATE TABLE midas.report_schedules (
    tenant_id uuid NOT NULL REFERENCES midas.tenants(id),
    id uuid NOT NULL,
    every text NOT NULL CHECK (every IN ('week', 'month')),
    zone text NOT NULL CHECK (length(zone) BETWEEN 1 AND 64),
    language text NOT NULL CHECK (language IN ('hu', 'en')),
    recipients text[] NOT NULL CHECK (cardinality(recipients) BETWEEN 1 AND 10),
    -- When the report of the running period goes out.
    next_at timestamptz NOT NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id)
);
-- One period for one recipient, once; the report itself is not stored.
CREATE TABLE midas.report_deliveries (
    tenant_id uuid NOT NULL,
    id uuid NOT NULL,
    schedule_id uuid NOT NULL,
    period_from date NOT NULL,
    days integer NOT NULL CHECK (days BETWEEN 1 AND 92),
    recipient text NOT NULL CHECK (length(recipient) <= 254),
    status text NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'sent', 'failed')),
    attempts integer NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    next_attempt_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    UNIQUE (tenant_id, schedule_id, period_from, recipient),
    FOREIGN KEY (tenant_id, schedule_id) REFERENCES midas.report_schedules(tenant_id, id) ON DELETE CASCADE
);
CREATE INDEX report_deliveries_due ON midas.report_deliveries (tenant_id, next_attempt_at) WHERE status = 'pending';
ALTER TABLE midas.report_schedules ENABLE ROW LEVEL SECURITY;
ALTER TABLE midas.report_schedules FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON midas.report_schedules
    USING (tenant_id = midas.current_tenant()) WITH CHECK (tenant_id = midas.current_tenant());
ALTER TABLE midas.report_deliveries ENABLE ROW LEVEL SECURITY;
ALTER TABLE midas.report_deliveries FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON midas.report_deliveries
    USING (tenant_id = midas.current_tenant()) WITH CHECK (tenant_id = midas.current_tenant());
GRANT SELECT, INSERT, DELETE, UPDATE (next_at) ON midas.report_schedules TO midas_runtime;
GRANT SELECT, INSERT, DELETE, UPDATE (status, attempts, next_attempt_at) ON midas.report_deliveries TO midas_runtime;
