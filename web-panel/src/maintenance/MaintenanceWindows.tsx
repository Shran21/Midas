import { type FormEvent, useCallback, useState } from "react";
import { api } from "../api";
import { useLive } from "../devices/useLive";
import { editorFocus } from "../editorFocus";
import { Icon } from "../Icon";
import type { Copy, Language } from "../i18n";
import { errorText } from "../SignIn";
import { maintenanceCopy } from "./copy";
import {
  clock,
  DURATIONS,
  dayNames,
  minutes,
  opensOn,
  ownWindow,
  toggled,
  type WindowScope,
  type WindowSpec,
} from "./model";

/** The windows of the customer, its sites and its groups. */
export function MaintenanceWindows({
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
  const c = maintenanceCopy[language];
  const load = useCallback(() => api.maintenanceWindows(tenant), [tenant]);
  const live = useLive(load, changes, fail);
  const [editing, setEditing] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{
    error: boolean;
    text: string;
  } | null>(null);
  const change = async (
    done: string,
    work: (csrf: string) => Promise<void>,
  ) => {
    setBusy(true);
    setMessage(null);
    try {
      await work(await confirmIdentity());
      setEditing(null);
      setMessage({ error: false, text: done });
      await live.reload();
    } catch (error) {
      if (!fail(error)) setMessage({ error: true, text: errorText(error, t) });
    } finally {
      setBusy(false);
    }
  };
  return (
    <section
      className="panel scripts-panel"
      aria-labelledby="maintenance-title"
    >
      <div className="panel-heading">
        <div className="panel-title">
          <Icon name="clock" />
          <h2 id="maintenance-title">{c.title}</h2>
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
      <ul className="scripts-list">
        {(live.value ?? []).map((scope) => {
          const own = ownWindow(scope);
          const named = `${c.level[scope.level]}: ${scope.name}`;
          return (
            <li key={`${scope.level}-${scope.id}`}>
              <div>
                <strong>{named}</strong>
                <small className="muted">
                  {own ? c.describe(own) : c.inherits}
                </small>
              </div>
              {editing !== scope.id && (
                <div className="scripts-actions">
                  <button
                    type="button"
                    className="button"
                    disabled={busy}
                    aria-label={`${own ? c.edit : c.set}, ${named}`}
                    onClick={() => {
                      setMessage(null);
                      setEditing(scope.id);
                    }}
                  >
                    {own ? c.edit : c.set}
                  </button>
                  {own && (
                    <button
                      type="button"
                      className="button"
                      disabled={busy}
                      aria-label={`${c.remove}, ${named}`}
                      onClick={() =>
                        void change(c.removed, (csrf) =>
                          api.clearMaintenanceWindow(
                            tenant,
                            scope.level,
                            scope.id,
                            csrf,
                          ),
                        )
                      }
                    >
                      {c.remove}
                    </button>
                  )}
                </div>
              )}
              {editing === scope.id && (
                <WindowForm
                  scope={scope}
                  language={language}
                  busy={busy}
                  onCancel={() => setEditing(null)}
                  onSave={(spec) =>
                    void change(c.saved, (csrf) =>
                      api.setMaintenanceWindow(
                        tenant,
                        scope.level,
                        scope.id,
                        spec,
                        csrf,
                      ),
                    )
                  }
                />
              )}
            </li>
          );
        })}
      </ul>
    </section>
  );
}

function WindowForm({
  scope,
  language,
  busy,
  onSave,
  onCancel,
}: {
  scope: WindowScope;
  language: Language;
  busy: boolean;
  onSave: (spec: WindowSpec) => void;
  onCancel: () => void;
}) {
  const c = maintenanceCopy[language];
  const own = ownWindow(scope);
  const [days, setDays] = useState(own?.days ?? 0);
  const [start, setStart] = useState(clock(own?.start_minute ?? 22 * 60));
  const [length, setLength] = useState(own?.duration_minutes ?? 240);
  const [zone, setZone] = useState(
    own?.zone ?? Intl.DateTimeFormat().resolvedOptions().timeZone,
  );
  const [error, setError] = useState<string | null>(null);
  const submit = (event: FormEvent) => {
    event.preventDefault();
    const at = minutes(start);
    if (days === 0) setError(c.noDay);
    else if (at === null) setError(c.noStart);
    else {
      setError(null);
      onSave({
        days,
        start_minute: at,
        duration_minutes: length,
        zone: zone.trim(),
      });
    }
  };
  // A length set through the API stays selectable.
  const lengths = DURATIONS.includes(length)
    ? DURATIONS
    : [...DURATIONS, length].sort((a, b) => a - b);
  return (
    <form
      ref={editorFocus}
      className="scripts-editor maintenance-form"
      onSubmit={submit}
    >
      <fieldset disabled={busy}>
        <legend className="sr-only">{scope.name}</legend>
        <fieldset className="scripts-parameters">
          <legend>{c.days}</legend>
          <div className="scripts-row">
            {dayNames(language).map((name, day) => (
              <label key={name} className="scripts-check">
                <input
                  type="checkbox"
                  checked={opensOn(days, day)}
                  onChange={() => setDays(toggled(days, day))}
                />
                {name}
              </label>
            ))}
          </div>
        </fieldset>
        <div className="scripts-row">
          <label className="field">
            <span>{c.start}</span>
            <input
              type="time"
              required
              value={start}
              onChange={(event) => setStart(event.target.value)}
            />
          </label>
          <label className="field">
            <span>{c.length}</span>
            <select
              value={length}
              onChange={(event) => setLength(Number(event.target.value))}
            >
              {lengths.map((item) => (
                <option key={item} value={item}>
                  {c.duration(item)}
                </option>
              ))}
            </select>
          </label>
          <label className="field">
            <span>{c.zone}</span>
            <input
              required
              maxLength={64}
              value={zone}
              onChange={(event) => setZone(event.target.value)}
            />
          </label>
        </div>
        {error && (
          <p role="alert" className="form-error">
            {error}
          </p>
        )}
        <div className="scripts-actions">
          <button type="submit" className="button primary">
            {busy ? c.saving : c.save}
          </button>
          <button type="button" className="button" onClick={onCancel}>
            {c.cancel}
          </button>
        </div>
      </fieldset>
    </form>
  );
}
