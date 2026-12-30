-- Installers an operator uploaded. The file lies in the package directory under its digest; what
-- describes it never changes once it is complete, because approvals and grants name both.
CREATE TABLE midas.packages (
    tenant_id uuid NOT NULL REFERENCES midas.tenants(id),
    id uuid NOT NULL,
    name text NOT NULL CHECK (length(btrim(name)) BETWEEN 1 AND 120),
    version text NOT NULL CHECK (length(btrim(version)) BETWEEN 1 AND 64),
    format text NOT NULL CHECK (format IN ('msi', 'exe')),
    -- The subject name its signature must carry; empty when an unsigned file was allowed.
    signer text NOT NULL CHECK (length(signer) <= 200),
    arguments jsonb NOT NULL CHECK (jsonb_typeof(arguments) = 'array'),
    success_codes integer[] NOT NULL,
    -- How the device tells that it is installed.
    product_code text NOT NULL DEFAULT '' CHECK (length(product_code) <= 38),
    detect_name text NOT NULL DEFAULT '' CHECK (length(detect_name) <= 200),
    detect_version text NOT NULL DEFAULT '' CHECK (length(detect_version) <= 64),
    size bigint NOT NULL CHECK (size > 0),
    sha256 bytea CHECK (octet_length(sha256) = 32),
    -- What approvals, runs and grants call it: the digest of everything above.
    update_id uuid,
    status text NOT NULL DEFAULT 'uploading' CHECK (status IN ('uploading', 'ready', 'archived')),
    created_by uuid NOT NULL REFERENCES midas.operators(id),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    CHECK ((status = 'uploading') = (sha256 IS NULL) AND (sha256 IS NULL) = (update_id IS NULL))
);
CREATE UNIQUE INDEX packages_update ON midas.packages (tenant_id, update_id)
    WHERE status = 'ready';
ALTER TABLE midas.packages ENABLE ROW LEVEL SECURITY;
ALTER TABLE midas.packages FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON midas.packages
    USING (tenant_id = midas.current_tenant()) WITH CHECK (tenant_id = midas.current_tenant());
GRANT SELECT, INSERT, UPDATE, DELETE ON midas.packages TO midas_runtime;

ALTER TABLE midas.device_patches
    DROP CONSTRAINT device_patches_kind_check,
    ADD CONSTRAINT device_patches_kind_check
        CHECK (kind IN ('windows', 'machine', 'user', 'linux', 'package'));
ALTER TABLE midas.device_patch_sources
    DROP CONSTRAINT device_patch_sources_kind_check,
    ADD CONSTRAINT device_patch_sources_kind_check
        CHECK (kind IN ('windows', 'machine', 'user', 'linux', 'package'));

-- The installation the latest successful search followed: that search tells what it achieved.
ALTER TABLE midas.device_patch_sources
    ADD COLUMN after_run uuid,
    -- The agent's number for the latest search; the same one arrives again on reconnecting.
    ADD COLUMN search bigint;

-- Uploading installers is apart from approving updates.
INSERT INTO midas.permissions (name) VALUES ('package.manage');
ALTER TABLE midas.role_permissions DISABLE TRIGGER protect_builtin_permissions;
INSERT INTO midas.role_permissions (role_id, permission, effect)
    VALUES ('00000000-0000-4000-8000-000000000001', 'package.manage', 'allow');
ALTER TABLE midas.role_permissions ENABLE TRIGGER protect_builtin_permissions;
