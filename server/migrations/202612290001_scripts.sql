-- The script library. A version never changes once saved: a run names the version it was signed
-- for, and the audit's digest must keep describing the same text.
CREATE TABLE midas.scripts (
    tenant_id uuid NOT NULL REFERENCES midas.tenants(id),
    id uuid NOT NULL,
    name text NOT NULL CHECK (length(btrim(name)) BETWEEN 1 AND 120),
    description text NOT NULL DEFAULT '' CHECK (length(description) <= 1000),
    archived boolean NOT NULL DEFAULT false,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id)
);
CREATE UNIQUE INDEX scripts_name ON midas.scripts (tenant_id, lower(name)) WHERE NOT archived;

CREATE TABLE midas.script_versions (
    tenant_id uuid NOT NULL,
    script_id uuid NOT NULL,
    version integer NOT NULL CHECK (version > 0),
    language text NOT NULL CHECK (language IN ('powershell7', 'powershell51', 'cmd', 'bash')),
    body text NOT NULL CHECK (octet_length(body) BETWEEN 1 AND 65536),
    parameters jsonb NOT NULL CHECK (jsonb_typeof(parameters) = 'array'),
    timeout_seconds integer NOT NULL CHECK (timeout_seconds BETWEEN 1 AND 3600),
    sha256 bytea NOT NULL CHECK (octet_length(sha256) = 32),
    note text NOT NULL DEFAULT '' CHECK (length(note) <= 200),
    created_by uuid REFERENCES midas.operators(id) ON DELETE SET NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, script_id, version),
    FOREIGN KEY (tenant_id, script_id) REFERENCES midas.scripts(tenant_id, id)
);

ALTER TABLE midas.scripts ENABLE ROW LEVEL SECURITY;
ALTER TABLE midas.scripts FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON midas.scripts
    USING (tenant_id = midas.current_tenant()) WITH CHECK (tenant_id = midas.current_tenant());
ALTER TABLE midas.script_versions ENABLE ROW LEVEL SECURITY;
ALTER TABLE midas.script_versions FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON midas.script_versions
    USING (tenant_id = midas.current_tenant()) WITH CHECK (tenant_id = midas.current_tenant());
GRANT SELECT, INSERT, UPDATE ON midas.scripts TO midas_runtime;
GRANT SELECT, INSERT ON midas.script_versions TO midas_runtime;

-- Writing scripts is apart from running them.
INSERT INTO midas.permissions (name) VALUES ('script.manage');
ALTER TABLE midas.role_permissions DISABLE TRIGGER protect_builtin_permissions;
INSERT INTO midas.role_permissions (role_id, permission, effect)
    VALUES ('00000000-0000-4000-8000-000000000001', 'script.manage', 'allow');
ALTER TABLE midas.role_permissions ENABLE TRIGGER protect_builtin_permissions;
