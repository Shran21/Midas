-- Who suspended new work on devices, for one customer or for all of them, and who lifted it.
CREATE TABLE midas.emergency_stops (
    id uuid PRIMARY KEY,
    -- Empty when it covers every customer.
    tenant_id uuid REFERENCES midas.tenants(id),
    reason text NOT NULL CHECK (length(reason) BETWEEN 3 AND 500),
    started_by uuid REFERENCES midas.operators(id) ON DELETE SET NULL,
    started_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    lifted_by uuid REFERENCES midas.operators(id) ON DELETE SET NULL,
    lifted_at timestamptz
);
CREATE UNIQUE INDEX emergency_stops_active ON midas.emergency_stops
    (coalesce(tenant_id, '00000000-0000-0000-0000-000000000000'::uuid)) WHERE lifted_at IS NULL;
GRANT SELECT, INSERT, UPDATE (lifted_by, lifted_at) ON midas.emergency_stops TO midas_runtime;

INSERT INTO midas.permissions (name) VALUES ('emergency.stop');
ALTER TABLE midas.role_permissions DISABLE TRIGGER protect_builtin_permissions;
INSERT INTO midas.role_permissions (role_id, permission, effect)
    VALUES ('00000000-0000-4000-8000-000000000001', 'emergency.stop', 'allow');
ALTER TABLE midas.role_permissions ENABLE TRIGGER protect_builtin_permissions;
