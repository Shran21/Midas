-- Processes and services are apart from files and from the terminal; only administrators get the
-- right by default.
INSERT INTO midas.permissions (name) VALUES ('system.manage');
ALTER TABLE midas.role_permissions DISABLE TRIGGER protect_builtin_permissions;
INSERT INTO midas.role_permissions (role_id, permission, effect)
    VALUES ('00000000-0000-4000-8000-000000000001', 'system.manage', 'allow');
ALTER TABLE midas.role_permissions ENABLE TRIGGER protect_builtin_permissions;

-- Sessions with the background tools are kept beside the terminals.
ALTER TABLE midas.terminals
    DROP CONSTRAINT terminals_shell_check,
    ADD CONSTRAINT terminals_shell_check CHECK (
        shell IN ('powershell7', 'powershell51', 'cmd', 'bash') OR shell ~ '^tools\.r?w?s?$');
