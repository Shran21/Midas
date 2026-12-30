-- What happened on the devices is kept for as long as the customer's policy says.
ALTER TABLE midas.script_runs ADD COLUMN output_removed boolean NOT NULL DEFAULT false;
GRANT DELETE ON midas.script_runs, midas.script_jobs, midas.script_job_devices,
    midas.device_restarts, midas.patch_runs, midas.domain_checks, midas.domain_joins,
    midas.terminals, midas.alerts, midas.alert_notifications, midas.alert_deliveries,
    midas.device_connectivity, midas.directory_computers TO midas_runtime;
