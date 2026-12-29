-- Restarts an operator confirmed for one device, and what became of each.
CREATE TABLE midas.device_restarts (
    tenant_id uuid NOT NULL,
    id uuid NOT NULL,
    device_id uuid NOT NULL,
    operator_id uuid NOT NULL REFERENCES midas.operators(id),
    warning_seconds integer NOT NULL CHECK (warning_seconds BETWEEN 60 AND 3600),
    -- How many times signed-in users may ask for later, and how many times they did.
    postponements integer NOT NULL CHECK (postponements BETWEEN 0 AND 5),
    postponed integer NOT NULL DEFAULT 0 CHECK (postponed BETWEEN 0 AND postponements),
    outside_window boolean NOT NULL,
    status text NOT NULL DEFAULT 'waiting' CHECK (status IN
        ('waiting', 'warning', 'restarting', 'returned', 'failed', 'refused', 'cancelled',
         'expired')),
    -- What a waiting restart waits for, or why it ended.
    reason text CHECK (reason ~ '^[a-z_]{1,32}$'),
    not_before timestamptz NOT NULL DEFAULT clock_timestamp(),
    expires_at timestamptz NOT NULL,
    delivered_at timestamptz,
    -- Until when the device has to be back after a restart.
    deadline_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    finished_at timestamptz,
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, device_id) REFERENCES midas.devices(tenant_id, id)
);
CREATE INDEX device_restarts_device
    ON midas.device_restarts (tenant_id, device_id, created_at DESC);
CREATE UNIQUE INDEX device_restarts_open ON midas.device_restarts (tenant_id, device_id)
    WHERE status IN ('waiting', 'warning', 'restarting');
ALTER TABLE midas.device_restarts ENABLE ROW LEVEL SECURITY;
ALTER TABLE midas.device_restarts FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON midas.device_restarts
    USING (tenant_id = midas.current_tenant()) WITH CHECK (tenant_id = midas.current_tenant());
GRANT SELECT, INSERT, UPDATE ON midas.device_restarts TO midas_runtime;
