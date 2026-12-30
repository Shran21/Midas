-- Packages of a Linux device's own repositories join the updates.
ALTER TABLE midas.device_patches
    DROP CONSTRAINT device_patches_kind_check,
    ADD CONSTRAINT device_patches_kind_check
        CHECK (kind IN ('windows', 'machine', 'user', 'linux'));
ALTER TABLE midas.device_patch_sources
    DROP CONSTRAINT device_patch_sources_kind_check,
    ADD CONSTRAINT device_patch_sources_kind_check
        CHECK (kind IN ('windows', 'machine', 'user', 'linux')),
    DROP CONSTRAINT device_patch_sources_access_check,
    ADD CONSTRAINT device_patch_sources_access_check
        CHECK (access IN ('available', 'failed', 'no_powershell7', 'no_module', 'no_winget',
            'unsupported_windows', 'policy', 'no_user', 'no_helper'));
