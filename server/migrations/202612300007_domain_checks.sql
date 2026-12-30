-- What was found before joining a device to the customer's domain. Joining asks for a recent
-- check without a failed item, for the same unit and name.
CREATE TABLE midas.domain_checks (
    tenant_id uuid NOT NULL,
    id uuid NOT NULL,
    device_id uuid NOT NULL,
    operator_id uuid REFERENCES midas.operators(id) ON DELETE SET NULL,
    connector_revision bigint NOT NULL,
    domain text NOT NULL CHECK (length(domain) BETWEEN 3 AND 253),
    unit text NOT NULL CHECK (length(unit) BETWEEN 3 AND 512),
    name text NOT NULL CHECK (name ~ '^[A-Za-z0-9-]{1,15}$'),
    current_name text NOT NULL CHECK (length(current_name) <= 64),
    ready boolean NOT NULL,
    items jsonb NOT NULL CHECK (jsonb_typeof(items) = 'array'),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, device_id) REFERENCES midas.devices(tenant_id, id)
);
CREATE INDEX domain_checks_device ON midas.domain_checks (tenant_id, device_id, created_at DESC);
ALTER TABLE midas.domain_checks ENABLE ROW LEVEL SECURITY;
ALTER TABLE midas.domain_checks FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON midas.domain_checks
    USING (tenant_id = midas.current_tenant()) WITH CHECK (tenant_id = midas.current_tenant());
GRANT SELECT, INSERT ON midas.domain_checks TO midas_runtime;
