import { type FormEvent, useCallback, useId, useState } from "react";
import { ApiError, api, type Tenant } from "../api";
import { useLive } from "../devices/useLive";
import { Icon } from "../Icon";
import type { Copy, Language } from "../i18n";
import { errorText } from "../SignIn";
import { ConfirmDialog } from "../tools/ConfirmDialog";
import { directoryCopy } from "./copy";
import type { NewProvider, Provider } from "./model";

const EMPTY = {
  tenant: "",
  kind: "entra" as NewProvider["kind"],
  domain: "",
  issuer: "",
  client: "",
  secret: "",
  ca: "",
};

/** For the administrators of the platform: whose sign-in page a domain leads to. */
export function Providers({
  tenants,
  t,
  language,
  changes,
  fail,
  confirmIdentity,
}: {
  tenants: Tenant[];
  t: Copy;
  language: Language;
  changes: number;
  fail: (error: unknown) => boolean;
  confirmIdentity: (force?: boolean, margin?: number) => Promise<string>;
}) {
  const c = directoryCopy[language];
  const id = useId();
  const live = useLive(
    useCallback(() => api.providers(), []),
    changes,
    fail,
  );
  const [form, setForm] = useState(EMPTY);
  const [renewing, setRenewing] = useState<string | null>(null);
  const [secret, setSecret] = useState("");
  const [asking, setAsking] = useState<Provider | null>(null);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{
    error: boolean;
    text: string;
  } | null>(null);
  const act = async (
    done: string,
    work: (csrf: string) => Promise<unknown>,
    refused?: (error: ApiError) => string | null,
  ) => {
    setBusy(true);
    setMessage(null);
    try {
      await work(await confirmIdentity());
      setMessage({ error: false, text: done });
      return true;
    } catch (error) {
      const known = error instanceof ApiError ? refused?.(error) : null;
      if (known) setMessage({ error: true, text: known });
      else if (!fail(error))
        setMessage({ error: true, text: errorText(error, t) });
      return false;
    } finally {
      await live.reload();
      setBusy(false);
    }
  };
  const add = async (event: FormEvent) => {
    event.preventDefault();
    const added = await act(
      c.added,
      (csrf) =>
        api.addProvider(
          {
            tenant: form.tenant,
            kind: form.kind,
            domain: form.domain.trim(),
            issuer: form.issuer.trim(),
            client_id: form.client.trim(),
            client_secret: form.secret,
            ca_pem: form.ca.trim() || null,
          },
          csrf,
        ),
      (error) =>
        error.status === 400 ? c.wrong : error.status === 409 ? c.taken : null,
    );
    if (added) setForm(EMPTY);
  };
  const renew = async (event: FormEvent, provider: string) => {
    event.preventDefault();
    if (
      await act(c.renewed, (csrf) => api.renewProvider(provider, secret, csrf))
    )
      setRenewing(null);
    setSecret("");
  };
  const field = (
    name: "domain" | "issuer" | "client" | "secret",
    label: string,
    placeholder = "",
  ) => (
    <label className="field">
      <span>{label}</span>
      <input
        type={name === "secret" ? "password" : "text"}
        required
        autoComplete="off"
        spellCheck={false}
        maxLength={name === "secret" ? 1024 : 500}
        placeholder={placeholder}
        disabled={busy}
        value={form[name]}
        onChange={(event) => setForm({ ...form, [name]: event.target.value })}
      />
    </label>
  );
  return (
    <section className="panel scripts-panel" aria-labelledby={`${id}-title`}>
      <div className="panel-heading">
        <div className="panel-title">
          <Icon name="key" />
          <h2 id={`${id}-title`}>{c.title}</h2>
        </div>
      </div>
      <p className="panel-description">{c.hint}</p>
      {message && (
        <p
          role={message.error ? "alert" : "status"}
          className={message.error ? "form-error" : "notice"}
        >
          {message.text}
        </p>
      )}
      {live.error ? (
        <p role="alert" className="form-error">
          {errorText(live.error, t)}
        </p>
      ) : null}
      {!live.value && !live.error && (
        <p className="loading-line">{t.loading}</p>
      )}
      {live.value?.length === 0 && <p className="muted">{c.none}</p>}
      {live.value && live.value.length > 0 && (
        <ul className="scripts-list">
          {live.value.map((one) => (
            <li key={one.id}>
              <div>
                <strong>{one.domain}</strong>
                <small className="muted">
                  {[c.kinds[one.kind], one.tenant_name, one.issuer]
                    .filter(Boolean)
                    .join(" · ")}
                </small>
              </div>
              <div className="scripts-actions">
                {one.kind !== "ldap" && renewing !== one.id && (
                  <button
                    type="button"
                    className="button"
                    disabled={busy}
                    aria-label={`${c.renew}: ${one.domain}`}
                    onClick={() => {
                      setSecret("");
                      setRenewing(one.id);
                    }}
                  >
                    {c.renew}
                  </button>
                )}
                <button
                  type="button"
                  className="button danger"
                  disabled={busy}
                  aria-label={`${c.remove}: ${one.domain}`}
                  onClick={() => setAsking(one)}
                >
                  {c.remove}
                </button>
              </div>
              {renewing === one.id && (
                <form
                  className="scripts-actions"
                  onSubmit={(event) => void renew(event, one.id)}
                >
                  <label className="field">
                    <span>{c.secret}</span>
                    <input
                      type="password"
                      required
                      autoComplete="off"
                      maxLength={1024}
                      disabled={busy}
                      value={secret}
                      onChange={(event) => setSecret(event.target.value)}
                    />
                  </label>
                  <button
                    type="submit"
                    className="button primary"
                    disabled={busy}
                  >
                    {c.save}
                  </button>
                  <button
                    type="button"
                    className="button"
                    disabled={busy}
                    onClick={() => setRenewing(null)}
                  >
                    {c.cancel}
                  </button>
                </form>
              )}
            </li>
          ))}
        </ul>
      )}
      <form className="scripts-editor" onSubmit={(event) => void add(event)}>
        <label className="field">
          <span>{c.customer}</span>
          <select
            required
            disabled={busy}
            value={form.tenant}
            onChange={(event) =>
              setForm({ ...form, tenant: event.target.value })
            }
          >
            <option value="" />
            {tenants.map((tenant) => (
              <option key={tenant.id} value={tenant.id}>
                {tenant.name}
              </option>
            ))}
          </select>
        </label>
        <label className="field">
          <span>{c.kind}</span>
          <select
            disabled={busy}
            value={form.kind}
            onChange={(event) =>
              setForm({
                ...form,
                kind: event.target.value === "adfs" ? "adfs" : "entra",
              })
            }
          >
            <option value="entra">{c.kinds.entra}</option>
            <option value="adfs">{c.kinds.adfs}</option>
          </select>
        </label>
        {field("domain", c.domain, "ceg.example")}
        {field("issuer", c.issuer, c.issuerHint[form.kind])}
        {field("client", c.client)}
        {field("secret", c.secret)}
        <label className="field">
          <span>{c.ca}</span>
          <textarea
            rows={3}
            spellCheck={false}
            maxLength={65536}
            disabled={busy}
            value={form.ca}
            onChange={(event) => setForm({ ...form, ca: event.target.value })}
          />
        </label>
        <p className="muted">
          {c.callback} <code>{`${window.location.origin}/oidc/callback`}</code>
        </p>
        <div className="scripts-actions">
          <button type="submit" className="button primary" disabled={busy}>
            {c.add}
          </button>
        </div>
      </form>
      {asking && (
        <ConfirmDialog
          question={c.ask(asking.domain)}
          cancel={c.cancel}
          onAnswer={(yes) => {
            setAsking(null);
            if (yes)
              void act(c.removed, (csrf) =>
                api.removeProvider(asking.id, csrf),
              );
          }}
        />
      )}
    </section>
  );
}
