INSERT INTO midas.permissions (name) VALUES
    ('remote.record'), ('recording.read'), ('recording.manage');
-- Built-in roles are immutable at runtime; the administrator role must still hold every permission.
ALTER TABLE midas.role_permissions DISABLE TRIGGER protect_builtin_permissions;
INSERT INTO midas.role_permissions (role_id, permission, effect)
    SELECT '00000000-0000-4000-8000-000000000001', name, 'allow' FROM midas.permissions
    WHERE name IN ('remote.record', 'recording.read', 'recording.manage');
ALTER TABLE midas.role_permissions ENABLE TRIGGER protect_builtin_permissions;

-- Recordings the server itself allowed to be made; nothing else is accepted from an agent.
CREATE TABLE midas.recordings (
    tenant_id uuid NOT NULL,
    -- The request of the session.
    id uuid NOT NULL,
    device_id uuid NOT NULL,
    operator_id uuid REFERENCES midas.operators(id) ON DELETE SET NULL,
    started_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    -- The rule when it was made; a later rule can only shorten it.
    keep_days integer NOT NULL CHECK (keep_days BETWEEN 1 AND 365),
    -- Empty until everything has arrived.
    kept_at timestamptz,
    complete boolean NOT NULL DEFAULT false,
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, device_id) REFERENCES midas.devices(tenant_id, id)
);
CREATE INDEX recordings_started ON midas.recordings (tenant_id, started_at DESC);
CREATE TABLE midas.recording_parts (
    tenant_id uuid NOT NULL,
    recording_id uuid NOT NULL,
    part integer NOT NULL CHECK (part BETWEEN 0 AND 499),
    after_ms bigint NOT NULL CHECK (after_ms >= 0),
    length_ms bigint CHECK (length_ms >= 0),
    width integer NOT NULL CHECK (width > 0),
    height integer NOT NULL CHECK (height > 0),
    bytes bigint NOT NULL CHECK (bytes >= 0),
    PRIMARY KEY (tenant_id, recording_id, part),
    FOREIGN KEY (tenant_id, recording_id) REFERENCES midas.recordings(tenant_id, id) ON DELETE CASCADE
);
ALTER TABLE midas.recordings ENABLE ROW LEVEL SECURITY;
ALTER TABLE midas.recordings FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON midas.recordings
    USING (tenant_id = midas.current_tenant()) WITH CHECK (tenant_id = midas.current_tenant());
ALTER TABLE midas.recording_parts ENABLE ROW LEVEL SECURITY;
ALTER TABLE midas.recording_parts FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON midas.recording_parts
    USING (tenant_id = midas.current_tenant()) WITH CHECK (tenant_id = midas.current_tenant());
GRANT SELECT, INSERT, DELETE, UPDATE (kept_at, complete) ON midas.recordings TO midas_runtime;
GRANT SELECT, INSERT, DELETE ON midas.recording_parts TO midas_runtime;
