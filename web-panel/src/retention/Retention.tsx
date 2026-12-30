import { type FormEvent, useCallback, useState } from "react";
import { api } from "../api";
import { useLive } from "../devices/useLive";
import { Icon } from "../Icon";
import type { Copy, Language } from "../i18n";
import { errorText } from "../SignIn";
import { retentionCopy } from "./copy";
import { type Limit, limitsOf, parseDays } from "./model";

/** How long the customer's operational history is kept. */
export function Retention({
  tenant,
  t,
  language,
  changes,
  fail,
  confirmIdentity,
}: {
  tenant: string;
  t: Copy;
  language: Language;
  changes: number;
  fail: (error: unknown) => boolean;
  confirmIdentity: (force?: boolean, margin?: number) => Promise<string>;
}) {
  const c = retentionCopy[language];
  const load = useCallback(() => api.policies(tenant), [tenant]);
  const live = useLive(load, changes, fail);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{
    error: boolean;
    text: string;
  } | null>(null);
  const save = async (limit: Limit, text: string) => {
    const days = parseDays(text, limit);
    if (days === null) {
      setMessage({ error: true, text: c.range(limit.minimum, limit.maximum) });
      return;
    }
    setBusy(true);
    setMessage(null);
    try {
      const csrf = await confirmIdentity();
      await api.setPolicy(tenant, "tenant", tenant, limit.key, days, csrf);
      setMessage({ error: false, text: c.saved });
    } catch (error) {
      if (!fail(error)) setMessage({ error: true, text: errorText(error, t) });
    } finally {
      await live.reload();
      setBusy(false);
    }
  };
  return (
    <section className="panel scripts-panel" aria-labelledby="retention-title">
      <div className="panel-heading">
        <div className="panel-title">
          <Icon name="clock" />
          <h2 id="retention-title">{c.title}</h2>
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
      {live.value && (
        <ul className="scripts-list">
          {limitsOf(live.value).map((limit) => (
            <Days
              key={`${limit.key} ${limit.value}`}
              limit={limit}
              label={c.labels[limit.key]}
              hint={c.hints[limit.key]}
              save={c.save}
              busy={busy}
              onSave={(text) => void save(limit, text)}
            />
          ))}
        </ul>
      )}
    </section>
  );
}

function Days({
  limit,
  label,
  hint,
  save,
  busy,
  onSave,
}: {
  limit: Limit;
  label: string;
  hint: string;
  save: string;
  busy: boolean;
  onSave: (text: string) => void;
}) {
  const [text, setText] = useState(String(limit.value));
  const submit = (event: FormEvent) => {
    event.preventDefault();
    onSave(text);
  };
  return (
    <li>
      <div>
        <strong>{label}</strong>
        <small className="muted">{hint}</small>
      </div>
      <form className="scripts-actions" onSubmit={submit}>
        <label className="field">
          <span className="sr-only">{label}</span>
          <input
            type="number"
            inputMode="numeric"
            min={limit.minimum}
            max={limit.maximum}
            required
            disabled={busy}
            value={text}
            onChange={(event) => setText(event.target.value)}
          />
        </label>
        <button
          type="submit"
          className="button"
          disabled={busy || text === String(limit.value)}
          aria-label={`${save}: ${label}`}
        >
          {save}
        </button>
      </form>
    </li>
  );
}
