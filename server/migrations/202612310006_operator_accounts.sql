-- An account a customer's directory vouches for: its password, and its end, are decided there.
ALTER TABLE midas.operators ADD COLUMN from_directory boolean NOT NULL DEFAULT false;
ALTER TABLE midas.directory_identities NO FORCE ROW LEVEL SECURITY;
UPDATE midas.operators SET from_directory = true
    WHERE id IN (SELECT operator_id FROM midas.directory_identities);
ALTER TABLE midas.directory_identities FORCE ROW LEVEL SECURITY;
