-- Browsers of operators that want to hear about alerts. The address and keys are a secret between
-- the browser and this server, so they are stored encrypted.
CREATE TABLE midas.push_subscriptions (
    id uuid PRIMARY KEY,
    operator_id uuid NOT NULL REFERENCES midas.operators(id) ON DELETE CASCADE,
    -- Of the address, so that a browser is there only once.
    digest bytea NOT NULL UNIQUE CHECK (octet_length(digest) = 32),
    sealed bytea NOT NULL CHECK (octet_length(sealed) BETWEEN 41 AND 4096),
    label text NOT NULL CHECK (length(btrim(label)) BETWEEN 1 AND 80),
    language text NOT NULL CHECK (language IN ('hu', 'en')),
    severity text NOT NULL CHECK (severity IN ('warning', 'critical')),
    -- Device and cause too, although they show on a locked screen.
    details boolean NOT NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    last_error text CHECK (last_error ~ '^[a-z0-9_]{1,32}$')
);
CREATE INDEX push_subscriptions_operator ON midas.push_subscriptions (operator_id);
-- The server's own key pair, by which push services know who sends.
CREATE TABLE midas.push_key (
    single boolean PRIMARY KEY DEFAULT true CHECK (single),
    sealed bytea NOT NULL,
    public_key bytea NOT NULL CHECK (octet_length(public_key) = 65)
);
CREATE TABLE midas.push_deliveries (
    tenant_id uuid NOT NULL,
    id uuid NOT NULL,
    alert_id uuid NOT NULL,
    subscription_id uuid NOT NULL REFERENCES midas.push_subscriptions(id) ON DELETE CASCADE,
    attempts integer NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    next_attempt_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, alert_id) REFERENCES midas.alerts(tenant_id, id) ON DELETE CASCADE
);
CREATE INDEX push_deliveries_due ON midas.push_deliveries (tenant_id, next_attempt_at);
CREATE INDEX push_deliveries_alert ON midas.push_deliveries (tenant_id, alert_id);
CREATE INDEX push_deliveries_subscription ON midas.push_deliveries (subscription_id);
ALTER TABLE midas.push_deliveries ENABLE ROW LEVEL SECURITY;
ALTER TABLE midas.push_deliveries FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON midas.push_deliveries
    USING (tenant_id = midas.current_tenant()) WITH CHECK (tenant_id = midas.current_tenant());
GRANT SELECT, INSERT, UPDATE, DELETE ON midas.push_subscriptions, midas.push_deliveries TO midas_runtime;
GRANT SELECT, INSERT ON midas.push_key TO midas_runtime;
