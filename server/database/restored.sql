-- Runs once on a restored database, before the server starts on it. The caller has begun the
-- transaction and filled two temporary tables: `restoring` (backup_at, free_checkpoint, reason)
-- and `revoked_since` (fingerprint, revoked_at).

-- Who was turned away after the backup stays turned away.
UPDATE midas.agent_credentials c SET revoked_at = r.revoked_at
    FROM revoked_since r WHERE c.fingerprint = r.fingerprint AND c.revoked_at IS NULL;
UPDATE midas.devices d SET enrollment = 'revoked', decided_by = NULL, decided_at = clock_timestamp()
    WHERE d.enrollment = 'active'
    AND EXISTS (SELECT 1 FROM midas.agent_credentials c JOIN revoked_since r USING (fingerprint)
        WHERE c.tenant_id = d.tenant_id AND c.device_id = d.id)
    AND NOT EXISTS (SELECT 1 FROM midas.agent_credentials c
        WHERE c.tenant_id = d.tenant_id AND c.device_id = d.id AND c.revoked_at IS NULL);

-- What could be used once may have been used since.
DELETE FROM midas.browser_sessions;
UPDATE midas.enrollment_tokens SET expires_at = clock_timestamp()
    WHERE expires_at > clock_timestamp();
UPDATE midas.setup_tokens SET used_at = clock_timestamp() WHERE used_at IS NULL;

-- What was waiting or under way may have happened since, so none of it is started again.
UPDATE midas.script_runs SET status = 'cancelled', reason = 'restored', settled = true,
    finished_at = clock_timestamp() WHERE status IN ('waiting', 'pending', 'running');
UPDATE midas.script_runs SET settled = true WHERE NOT settled;
UPDATE midas.device_restarts SET status = 'cancelled', reason = 'restored',
    finished_at = clock_timestamp() WHERE status IN ('waiting', 'warning', 'restarting');
UPDATE midas.patch_runs SET status = 'cancelled', reason = 'restored',
    finished_at = clock_timestamp()
    WHERE status IN ('waiting', 'pending', 'installing', 'restart', 'verifying');
UPDATE midas.domain_joins SET status = 'cancelled', reason = 'restored', sealed = NULL,
    sealed_until = NULL, finished_at = clock_timestamp()
    WHERE status IN ('requested', 'provisioning', 'provisioned', 'delivered');
UPDATE midas.script_jobs SET next_at = NULL, cancelled_at = clock_timestamp()
    WHERE every = 'once' AND next_at <= clock_timestamp();
UPDATE midas.script_jobs j SET next_at = (
    SELECT min(o.at) FROM (
        SELECT ((j.starts_at AT TIME ZONE j.zone) + make_interval(days => n * p.days)) AT TIME ZONE j.zone AS at
        FROM (SELECT CASE j.every WHEN 'day' THEN 1 ELSE 7 END AS days) p,
            LATERAL generate_series(0, 3 + (extract(epoch FROM clock_timestamp() - j.starts_at) / 86400 / p.days)::integer) n
    ) o WHERE o.at > clock_timestamp())
    WHERE j.every <> 'once' AND j.next_at <= clock_timestamp();

-- Nothing new starts until an administrator of the platform has looked around.
INSERT INTO midas.emergency_stops (id, tenant_id, reason)
    SELECT gen_random_uuid(), NULL, reason FROM restoring
    WHERE NOT EXISTS (SELECT 1 FROM midas.emergency_stops WHERE tenant_id IS NULL AND lifted_at IS NULL);

INSERT INTO midas.restorations (backup_at, last_checkpoint, next_checkpoint)
    SELECT backup_at, last, greatest(free_checkpoint, last + 1) FROM restoring,
        (SELECT coalesce(max(number), 0) AS last FROM midas.audit_checkpoints) c;

INSERT INTO midas.platform_audit (action, outcome, details)
    SELECT 'server.restore', 'success', jsonb_build_object('backup_at', backup_at,
        'revocations', (SELECT count(*) FROM revoked_since)) FROM restoring;
DO $$
DECLARE tenant uuid;
BEGIN
    FOR tenant IN SELECT tenant_id FROM midas.audit_tenants ORDER BY tenant_id LOOP
        PERFORM set_config('midas.tenant_id', tenant::text, true);
        INSERT INTO midas.tenant_audit (tenant_id, action, outcome, details)
            SELECT tenant, 'server.restore', 'success', jsonb_build_object('backup_at', backup_at)
            FROM restoring;
    END LOOP;
END $$;
