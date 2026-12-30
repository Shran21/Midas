-- Signed statements of how far every audit chain had grown; their copies are kept elsewhere.
CREATE TABLE midas.audit_checkpoints (
    number bigint PRIMARY KEY CHECK (number > 0),
    created_at timestamptz NOT NULL,
    body text NOT NULL CHECK (octet_length(body) <= 4194304),
    hash bytea NOT NULL CHECK (octet_length(hash) = 32),
    signature bytea NOT NULL CHECK (octet_length(signature) = 64)
);
CREATE TRIGGER audit_immutable BEFORE UPDATE OR DELETE ON midas.audit_checkpoints
    FOR EACH ROW EXECUTE FUNCTION midas.audit_immutable();
CREATE TRIGGER audit_no_truncate BEFORE TRUNCATE ON midas.audit_checkpoints
    FOR EACH STATEMENT EXECUTE FUNCTION midas.audit_immutable();

CREATE TABLE midas.audit_deliveries (
    number bigint NOT NULL REFERENCES midas.audit_checkpoints(number),
    sink text NOT NULL CHECK (sink IN ('folder', 'https', 'mail')),
    attempts integer NOT NULL DEFAULT 0,
    next_attempt_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    delivered_at timestamptz,
    error text CHECK (error ~ '^[a-z_0-9]{1,40}$'),
    PRIMARY KEY (sink, number)
);
CREATE INDEX audit_deliveries_due ON midas.audit_deliveries(sink, number) WHERE delivered_at IS NULL;

-- Only identifiers: the server needs the list of chains, which row-level security hides from it.
CREATE TABLE midas.audit_tenants (tenant_id uuid PRIMARY KEY REFERENCES midas.tenants(id));
CREATE FUNCTION midas.audit_tenant_add() RETURNS trigger
LANGUAGE plpgsql SECURITY INVOKER SET search_path = pg_catalog AS $$
BEGIN
    INSERT INTO midas.audit_tenants (tenant_id) VALUES (NEW.id) ON CONFLICT DO NOTHING;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION midas.audit_tenant_add() FROM PUBLIC;
CREATE TRIGGER audit_tenant_add AFTER INSERT ON midas.tenants
    FOR EACH ROW EXECUTE FUNCTION midas.audit_tenant_add();
ALTER TABLE midas.tenants NO FORCE ROW LEVEL SECURITY;
INSERT INTO midas.audit_tenants (tenant_id) SELECT id FROM midas.tenants;
ALTER TABLE midas.tenants FORCE ROW LEVEL SECURITY;

GRANT SELECT, INSERT ON midas.audit_checkpoints, midas.audit_tenants TO midas_runtime;
GRANT SELECT, INSERT, UPDATE (attempts, next_attempt_at, delivered_at, error) ON midas.audit_deliveries TO midas_runtime;
