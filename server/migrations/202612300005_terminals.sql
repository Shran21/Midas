-- Terminals operators opened: who, as which account, how long and how it ended. What was typed
-- or printed is not stored, because it may hold passwords.
CREATE TABLE midas.terminals (
    tenant_id uuid NOT NULL,
    id uuid NOT NULL,
    device_id uuid NOT NULL,
    operator_id uuid REFERENCES midas.operators(id) ON DELETE SET NULL,
    shell text NOT NULL CHECK (shell IN ('powershell7', 'powershell51', 'cmd', 'bash')),
    run_as text NOT NULL CHECK (run_as IN ('service', 'user', 'root')),
    identity text NOT NULL CHECK (length(identity) BETWEEN 1 AND 128),
    -- Empty while it is open.
    ending text CHECK (ending ~ '^[a-z_]{1,32}$'),
    exit_code integer,
    typed_bytes bigint NOT NULL DEFAULT 0,
    printed_bytes bigint NOT NULL DEFAULT 0,
    opened_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    ended_at timestamptz,
    PRIMARY KEY (tenant_id, id),
    CHECK ((ending IS NULL) = (ended_at IS NULL)),
    FOREIGN KEY (tenant_id, device_id) REFERENCES midas.devices(tenant_id, id)
);
CREATE INDEX terminals_device ON midas.terminals (tenant_id, device_id, opened_at DESC);
ALTER TABLE midas.terminals ENABLE ROW LEVEL SECURITY;
ALTER TABLE midas.terminals FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON midas.terminals
    USING (tenant_id = midas.current_tenant()) WITH CHECK (tenant_id = midas.current_tenant());
GRANT SELECT, INSERT,
    UPDATE (ending, exit_code, typed_bytes, printed_bytes, ended_at) ON midas.terminals
    TO midas_runtime;
