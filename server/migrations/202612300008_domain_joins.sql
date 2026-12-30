-- Joining a device to the customer's domain. The package is sealed to a key only the device
-- holds; the server keeps it for a short time and drops it once it is used, refused or too old.
CREATE TABLE midas.domain_joins (
    tenant_id uuid NOT NULL,
    id uuid NOT NULL,
    device_id uuid NOT NULL,
    connector_id uuid NOT NULL,
    check_id uuid NOT NULL,
    operator_id uuid NOT NULL REFERENCES midas.operators(id),
    domain text NOT NULL,
    unit text NOT NULL,
    name text NOT NULL,
    reuse boolean NOT NULL,
    -- requested: the device is asked for its key; provisioning: the connector creates the
    -- computer; provisioned: the package waits for the device; delivered: the device has it;
    -- applied: it counts from the next restart.
    status text NOT NULL DEFAULT 'requested' CHECK (status IN ('requested', 'provisioning',
        'provisioned', 'delivered', 'applied', 'failed', 'expired', 'cancelled')),
    reason text CHECK (reason ~ '^[a-z_]{1,32}$'),
    -- The Windows error of a failed step.
    error bigint CHECK (error BETWEEN 0 AND 4294967295),
    recipient bytea CHECK (octet_length(recipient) = 32),
    sealed bytea CHECK (octet_length(sealed) BETWEEN 49 AND 32816),
    sealed_until timestamptz,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    finished_at timestamptz,
    PRIMARY KEY (tenant_id, id),
    CHECK (sealed IS NULL OR (status IN ('provisioned', 'delivered')
        AND recipient IS NOT NULL AND sealed_until IS NOT NULL)),
    FOREIGN KEY (tenant_id, device_id) REFERENCES midas.devices(tenant_id, id),
    FOREIGN KEY (tenant_id, connector_id) REFERENCES midas.devices(tenant_id, id),
    FOREIGN KEY (tenant_id, check_id) REFERENCES midas.domain_checks(tenant_id, id)
);
-- One at a time for a device, until the last one has a known end.
CREATE UNIQUE INDEX domain_joins_open ON midas.domain_joins (tenant_id, device_id)
    WHERE status IN ('requested', 'provisioning', 'provisioned', 'delivered', 'applied');
CREATE INDEX domain_joins_device ON midas.domain_joins (tenant_id, device_id, created_at DESC);
ALTER TABLE midas.domain_joins ENABLE ROW LEVEL SECURITY;
ALTER TABLE midas.domain_joins FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON midas.domain_joins
    USING (tenant_id = midas.current_tenant()) WITH CHECK (tenant_id = midas.current_tenant());
GRANT SELECT, INSERT, UPDATE (status, reason, error, recipient, sealed, sealed_until, finished_at)
    ON midas.domain_joins TO midas_runtime;
