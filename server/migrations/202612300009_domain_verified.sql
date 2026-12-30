-- What became of a join after the device's restart, as the device itself tells it. An uncertain
-- one stays open: nothing is repeated until a restart shows whether the device is a member.
ALTER TABLE midas.domain_joins
    ADD COLUMN applied_at timestamptz,
    ADD COLUMN asked_at timestamptz,
    -- When the device was first seen again after its restart.
    ADD COLUMN returned_at timestamptz,
    DROP CONSTRAINT domain_joins_status_check,
    ADD CONSTRAINT domain_joins_status_check CHECK (status IN ('requested', 'provisioning',
        'provisioned', 'delivered', 'applied', 'uncertain', 'joined', 'failed', 'expired',
        'cancelled'));
UPDATE midas.domain_joins SET applied_at = finished_at, finished_at = NULL WHERE status = 'applied';
ALTER TABLE midas.domain_joins
    ADD CONSTRAINT domain_joins_applied CHECK (
        status NOT IN ('applied', 'uncertain', 'joined') OR applied_at IS NOT NULL);
DROP INDEX midas.domain_joins_open;
CREATE UNIQUE INDEX domain_joins_open ON midas.domain_joins (tenant_id, device_id)
    WHERE status IN ('requested', 'provisioning', 'provisioned', 'delivered', 'applied',
        'uncertain');
GRANT UPDATE (applied_at, asked_at, returned_at) ON midas.domain_joins TO midas_runtime;
