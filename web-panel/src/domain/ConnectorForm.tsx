import { type FormEvent, useEffect, useState } from "react";
import { ApiError, api, type ConnectorView, type DeviceSummary } from "../api";
import { editorFocus } from "../editorFocus";
import type { Copy, Language } from "../i18n";
import { errorText } from "../SignIn";
import { scriptCopy } from "../scripts/copy";
import { domainCopy } from "./copy";
import { lines } from "./model";

/** Which device reads the customer's directory, and how far it may look. */
export function ConnectorForm({
  tenant,
  current,
  t,
  language,
  fail,
  confirmIdentity,
  onSaved,
  onClose,
}: {
  tenant: string;
  current: ConnectorView | null;
  t: Copy;
  language: Language;
  fail: (error: unknown) => boolean;
  confirmIdentity: (force?: boolean, margin?: number) => Promise<string>;
  onSaved: () => void;
  onClose: () => void;
}) {
  const c = domainCopy[language];
  const [devices, setDevices] = useState<DeviceSummary[] | null>(null);
  const [device, setDevice] = useState(current?.device_id ?? "");
  const [domain, setDomain] = useState(current?.domain ?? "");
  const [url, setUrl] = useState(current?.url ?? "ldaps://");
  const [ca, setCa] = useState("");
  const [bases, setBases] = useState(current?.base_dns.join("\n") ?? "");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // biome-ignore lint/correctness/useExhaustiveDependencies: the devices are read once per form
  useEffect(() => {
    let active = true;
    api.devices(tenant).then(
      (all) => {
        if (active)
          setDevices(all.filter((item) => item.enrollment === "active"));
      },
      (failure) => {
        if (active && !fail(failure)) setError(errorText(failure, t));
      },
    );
    return () => {
      active = false;
    };
  }, [tenant]);
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      const csrf = await confirmIdentity();
      await api.setConnector(
        tenant,
        {
          device_id: device,
          domain: domain.trim(),
          url: url.trim(),
          ca_pem: ca.trim(),
          base_dns: lines(bases),
        },
        csrf,
      );
      onSaved();
    } catch (failure) {
      if (!fail(failure))
        setError(
          failure instanceof ApiError &&
            failure.code === "fresh_passkey_required"
            ? scriptCopy[language].confirm
            : errorText(failure, t),
        );
    } finally {
      setBusy(false);
    }
  };
  return (
    <form
      ref={editorFocus}
      className="scripts-editor scripts-run"
      onSubmit={(event) => void submit(event)}
    >
      <fieldset disabled={busy}>
        <legend className="sr-only">{c.setTitle}</legend>
        <p className="field-hint">{c.setHint}</p>
        <div className="scripts-row">
          <label className="field">
            <span>{c.connector}</span>
            <select
              required
              value={device}
              onChange={(event) => setDevice(event.target.value)}
            >
              <option value="">—</option>
              {(devices ?? []).map((item) => (
                <option key={item.id} value={item.id}>
                  {item.name}
                </option>
              ))}
            </select>
          </label>
          <label className="field">
            <span>{c.domain}</span>
            <input
              required
              autoComplete="off"
              placeholder="corp.example"
              maxLength={253}
              value={domain}
              onChange={(event) => setDomain(event.target.value)}
            />
          </label>
          <label className="field">
            <span>{c.url}</span>
            <input
              required
              autoComplete="off"
              pattern="ldaps://.+"
              placeholder="ldaps://dc1.corp.example"
              maxLength={255}
              value={url}
              onChange={(event) => setUrl(event.target.value)}
            />
          </label>
        </div>
        <label className="field">
          <span>{c.bases}</span>
          <textarea
            required
            rows={3}
            spellCheck={false}
            placeholder="OU=Workstations,DC=corp,DC=example"
            value={bases}
            onChange={(event) => setBases(event.target.value)}
          />
        </label>
        <label className="field">
          <span>{c.ca}</span>
          <textarea
            required
            rows={5}
            spellCheck={false}
            maxLength={16_384}
            placeholder="-----BEGIN CERTIFICATE-----"
            value={ca}
            onChange={(event) => setCa(event.target.value)}
          />
        </label>
        {error && (
          <p role="alert" className="form-error">
            {error}
          </p>
        )}
        <div className="scripts-actions">
          <button type="submit" className="button primary">
            {busy ? c.saving : c.save}
          </button>
          <button type="button" className="button" onClick={onClose}>
            {c.cancel}
          </button>
        </div>
      </fieldset>
    </form>
  );
}
