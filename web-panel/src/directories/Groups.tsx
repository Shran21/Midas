import { type FormEvent, useCallback, useEffect, useId, useState } from "react";
import { api, type Role } from "../api";
import { useLive } from "../devices/useLive";
import { Icon } from "../Icon";
import type { Copy, Language } from "../i18n";
import { errorText } from "../SignIn";
import { directoryCopy } from "./copy";
import { groupFits } from "./model";

/** Which group of a directory gets which role in this customer. */
export function Groups({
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
  const c = directoryCopy[language];
  const id = useId();
  const live = useLive(
    useCallback(() => api.directoryGroups(tenant), [tenant]),
    changes,
    fail,
  );
  const [roles, setRoles] = useState<Role[]>([]);
  const [source, setSource] = useState("");
  const [group, setGroup] = useState("");
  const [role, setRole] = useState("");
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{
    error: boolean;
    text: string;
  } | null>(null);
  useEffect(() => {
    let active = true;
    api.roles().then(
      (found) => active && setRoles(found),
      (error) => active && fail(error),
    );
    return () => {
      active = false;
    };
  }, [fail]);
  const sources = live.value?.sources ?? [];
  const chosen = sources.find((one) => one.id === source) ?? sources[0];
  const act = async (
    done: string,
    work: (csrf: string) => Promise<unknown>,
  ) => {
    setBusy(true);
    setMessage(null);
    try {
      await work(await confirmIdentity());
      setMessage({ error: false, text: done });
      setGroup("");
    } catch (error) {
      if (!fail(error)) setMessage({ error: true, text: errorText(error, t) });
    } finally {
      await live.reload();
      setBusy(false);
    }
  };
  const add = (event: FormEvent) => {
    event.preventDefault();
    if (!chosen) return;
    if (!groupFits(chosen.kind, group)) {
      setMessage({ error: true, text: c.badGroup });
      return;
    }
    void act(c.mapped, (csrf) =>
      api.mapGroup(tenant, chosen.id, group.trim(), role, csrf),
    );
  };
  return (
    <section className="panel scripts-panel" aria-labelledby={`${id}-title`}>
      <div className="panel-heading">
        <div className="panel-title">
          <Icon name="key" />
          <h2 id={`${id}-title`}>{c.groupsTitle}</h2>
        </div>
      </div>
      <p className="panel-description">{c.groupsHint}</p>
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
      {live.value && !chosen && <p className="muted">{c.noSource}</p>}
      {live.value && chosen && live.value.mappings.length === 0 && (
        <p className="muted">{c.noMapping}</p>
      )}
      {live.value && live.value.mappings.length > 0 && (
        <ul className="scripts-list">
          {live.value.mappings.map((one) => {
            const from = sources.find((some) => some.id === one.directory_id);
            return (
              <li key={one.id}>
                <div>
                  <strong>{one.group}</strong>
                  <small className="muted">
                    {[one.role_name, one.narrowed && c.narrowed, from?.domain]
                      .filter(Boolean)
                      .join(" · ")}
                  </small>
                </div>
                <div className="scripts-actions">
                  <button
                    type="button"
                    className="button danger"
                    disabled={busy}
                    aria-label={`${c.unmap}: ${one.group}, ${one.role_name}`}
                    onClick={() =>
                      void act(c.unmapped, (csrf) =>
                        api.unmapGroup(tenant, one.id, csrf),
                      )
                    }
                  >
                    {c.unmap}
                  </button>
                </div>
              </li>
            );
          })}
        </ul>
      )}
      {chosen && (
        <form className="scripts-actions" onSubmit={add}>
          <label className="field">
            <span>{c.source}</span>
            <select
              disabled={busy}
              value={chosen.id}
              onChange={(event) => setSource(event.target.value)}
            >
              {sources.map((one) => (
                <option key={one.id} value={one.id}>
                  {one.domain} ({c.kinds[one.kind]})
                </option>
              ))}
            </select>
          </label>
          <label className="field">
            <span>{c.group}</span>
            <input
              required
              autoComplete="off"
              spellCheck={false}
              maxLength={500}
              disabled={busy}
              aria-describedby={`${id}-group`}
              value={group}
              onChange={(event) => setGroup(event.target.value)}
            />
            <small id={`${id}-group`} className="muted">
              {c.groupHint[chosen.kind]}
            </small>
          </label>
          <label className="field">
            <span>{c.role}</span>
            <select
              required
              disabled={busy}
              value={role}
              onChange={(event) => setRole(event.target.value)}
            >
              <option value="" />
              {roles.map((one) => (
                <option key={one.id} value={one.id}>
                  {one.name}
                </option>
              ))}
            </select>
          </label>
          <button type="submit" className="button primary" disabled={busy}>
            {c.map}
          </button>
        </form>
      )}
    </section>
  );
}
