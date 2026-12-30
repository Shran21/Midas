-- Application updates join those of Windows. An application's update_id is derived from whose it
-- is, its package and the offered version; the agent and the server compute the same one.
ALTER TABLE midas.device_patches
    ADD COLUMN kind text NOT NULL DEFAULT 'windows' CHECK (kind IN ('windows', 'machine', 'user')),
    ADD COLUMN package text NOT NULL DEFAULT '' CHECK (length(package) <= 255),
    ADD COLUMN installed text NOT NULL DEFAULT '' CHECK (length(installed) <= 128),
    ADD COLUMN version text NOT NULL DEFAULT '' CHECK (length(version) <= 128),
    ADD CHECK ((kind = 'windows') = (package = ''));

-- Each kind is searched for on its own, and one that cannot be says why.
CREATE TABLE midas.device_patch_sources (
    tenant_id uuid NOT NULL,
    device_id uuid NOT NULL,
    kind text NOT NULL CHECK (kind IN ('windows', 'machine', 'user')),
    access text NOT NULL CHECK (access IN ('available', 'failed', 'no_powershell7', 'no_module',
        'no_winget', 'unsupported_windows', 'policy', 'no_user')),
    code integer NOT NULL DEFAULT 0,
    checked_at timestamptz NOT NULL,
    -- The latest search that succeeded.
    searched_at timestamptz,
    PRIMARY KEY (tenant_id, device_id, kind),
    FOREIGN KEY (tenant_id, device_id) REFERENCES midas.devices(tenant_id, id)
);
ALTER TABLE midas.device_patch_sources ENABLE ROW LEVEL SECURITY;
ALTER TABLE midas.device_patch_sources FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON midas.device_patch_sources
    USING (tenant_id = midas.current_tenant()) WITH CHECK (tenant_id = midas.current_tenant());
GRANT SELECT, INSERT, UPDATE, DELETE ON midas.device_patch_sources TO midas_runtime;

INSERT INTO midas.device_patch_sources (tenant_id, device_id, kind, access, code, checked_at, searched_at)
    SELECT tenant_id, id, 'windows',
        CASE WHEN patches_error IS NULL THEN 'available' ELSE 'failed' END,
        coalesce(patches_error, 0), patches_searched_at, patches_searched_at
    FROM midas.devices WHERE patches_searched_at IS NOT NULL;
ALTER TABLE midas.devices DROP COLUMN patches_searched_at, DROP COLUMN patches_error;
