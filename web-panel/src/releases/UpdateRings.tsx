import { useCallback, useState } from "react";
import { api } from "../api";
import { useLive } from "../devices/useLive";
import { Icon } from "../Icon";
import type { Copy, Language } from "../i18n";
import { errorText } from "../SignIn";
import { releaseCopy } from "./copy";
import { type PolicyValue, RING } from "./model";

/** Which of the customer's devices get a new agent earlier. */
export function UpdateRings({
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
  const c = releaseCopy[language].rings;
  const load = useCallback(
    async () => ({
      scopes: await api.maintenanceWindows(tenant),
      values: (await api.policies(tenant)).values,
    }),
    [tenant],
  );
  const live = useLive(load, changes, fail);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{
    error: boolean;
    text: string;
  } | null>(null);
  const change = async (
    level: PolicyValue["level"],
    scope: string,
    value: string,
  ) => {
    setBusy(true);
    setMessage(null);
    try {
      const csrf = await confirmIdentity();
      await (value === ""
        ? api.clearPolicy(tenant, level, scope, RING, csrf)
        : api.setPolicy(tenant, level, scope, RING, Number(value), csrf));
      setMessage({ error: false, text: c.saved });
    } catch (error) {
      if (!fail(error)) setMessage({ error: true, text: errorText(error, t) });
    } finally {
      await live.reload();
      setBusy(false);
    }
  };
  return (
    <section className="panel scripts-panel" aria-labelledby="rings-title">
      <div className="panel-heading">
        <div className="panel-title">
          <Icon name="box" />
          <h2 id="rings-title">{c.title}</h2>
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
          {live.value.scopes.map((scope) => {
            const own = live.value?.values.find(
              (value) =>
                value.key === RING &&
                value.level === scope.level &&
                value.scope_id === scope.id,
            );
            return (
              <li key={`${scope.level} ${scope.id}`}>
                <div>
                  <strong>{scope.name}</strong>
                  <small className="muted">{c.levels[scope.level]}</small>
                </div>
                <label className="field">
                  <span className="sr-only">{c.label(scope.name)}</span>
                  <select
                    disabled={busy}
                    value={own?.value ?? ""}
                    onChange={(event) =>
                      void change(scope.level, scope.id, event.target.value)
                    }
                  >
                    <option value="">
                      {scope.level === "tenant" ? c.standard : c.inherit}
                    </option>
                    {c.names.map((name, ring) => (
                      <option key={name} value={ring}>
                        {name}
                      </option>
                    ))}
                  </select>
                </label>
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}
