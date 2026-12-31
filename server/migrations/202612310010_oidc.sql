-- Directories that sign people in themselves (Entra ID, AD FS) stand beside those asked over
-- LDAPS; groups, identities and domains work the same way for both.
ALTER TABLE midas.directories
    ADD COLUMN kind text NOT NULL DEFAULT 'ldap' CHECK (kind IN ('ldap', 'entra', 'adfs')),
    ADD COLUMN issuer text CHECK (issuer ~ '^https://[A-Za-z0-9.-]+(:[0-9]{1,5})?(/[A-Za-z0-9._~/-]*)?$'),
    ADD COLUMN client_id text CHECK (client_id ~ '^[!-~]{1,200}$'),
    -- Encrypted with the server's own key.
    ADD COLUMN client_secret bytea,
    ADD COLUMN created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    ALTER COLUMN url DROP NOT NULL,
    ALTER COLUMN base_dn DROP NOT NULL,
    ALTER COLUMN ca_pem DROP NOT NULL,
    ADD CHECK (CASE WHEN kind = 'ldap'
        THEN num_nonnulls(url, base_dn, ca_pem) = 3 AND num_nonnulls(issuer, client_id, client_secret) = 0
        ELSE num_nonnulls(url, base_dn) = 0 AND num_nonnulls(issuer, client_id, client_secret) = 3 END);
ALTER TABLE midas.browser_sessions DROP CONSTRAINT browser_sessions_authentication_method_check;
ALTER TABLE midas.browser_sessions ADD CONSTRAINT browser_sessions_authentication_method_check
    CHECK (authentication_method IN ('passkey', 'password_totp', 'recovery_code', 'directory', 'oidc'));
