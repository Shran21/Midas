import { useCallback, useEffect, useState } from "react";
import { api } from "../api";
import { useLive } from "../devices/useLive";
import { Icon } from "../Icon";
import type { Copy, Language } from "../i18n";
import { errorText } from "../SignIn";
import { recordingCopy } from "./copy";
import { clock, condition, type Recording } from "./model";

/** Recordings of remote support: who made them, and the films themselves. */
export function Recordings({
  tenant,
  manage,
  t,
  language,
  changes,
  fail,
  confirmIdentity,
}: {
  tenant: string;
  manage: boolean;
  t: Copy;
  language: Language;
  changes: number;
  fail: (error: unknown) => boolean;
  confirmIdentity: (force?: boolean, margin?: number) => Promise<string>;
}) {
  const c = recordingCopy[language];
  const load = useCallback(() => api.recordings(tenant), [tenant]);
  const live = useLive(load, changes, fail);
  const [busy, setBusy] = useState(false);
  const [asked, setAsked] = useState<string | null>(null);
  const [film, setFilm] = useState<{
    recording: string;
    part: number;
    url: string;
  } | null>(null);
  const [message, setMessage] = useState<{
    error: boolean;
    text: string;
  } | null>(null);
  // The film lives in this page's memory only as long as it is open.
  useEffect(
    () => () => {
      if (film) URL.revokeObjectURL(film.url);
    },
    [film],
  );
  const act = async (work: (csrf: string) => Promise<string | null>) => {
    setBusy(true);
    setMessage(null);
    try {
      const text = await work(await confirmIdentity());
      if (text) setMessage({ error: false, text });
    } catch (error) {
      if (!fail(error)) setMessage({ error: true, text: errorText(error, t) });
    } finally {
      setBusy(false);
    }
  };
  const watch = (recording: string, part: number) =>
    act(async (csrf) => {
      setFilm(null);
      const data = await api.recordingPart(tenant, recording, part, csrf);
      setFilm({ recording, part, url: URL.createObjectURL(data) });
      return null;
    });
  const remove = (recording: string) =>
    act(async (csrf) => {
      await api.deleteRecording(tenant, recording, csrf);
      setAsked(null);
      setFilm(null);
      await live.reload();
      return c.removed;
    });
  const moment = (at: number, time: boolean) =>
    new Date(at * 1000).toLocaleString(language === "hu" ? "hu-HU" : "en-GB", {
      dateStyle: "medium",
      ...(time ? { timeStyle: "short" } : {}),
    });
  const entry = (one: Recording) => {
    const state = condition(one);
    return (
      <li key={one.id}>
        <div>
          <strong>{one.device_name}</strong>
          <small className="muted">
            {moment(one.started_at, true)} · {c.by(one.operator_name)} ·{" "}
            {c.until(moment(one.expires_at, false))}
          </small>
          {state !== "ready" && <small className="muted">{c[state]}</small>}
          {state === "ready" && !one.complete && (
            <small className="muted">{c.cut}</small>
          )}
        </div>
        <div className="scripts-actions">
          {state === "ready" &&
            one.parts.map((part, index) => {
              const open = film?.recording === one.id && film.part === index;
              const name = c.part(
                index + 1,
                clock(part.after_ms),
                part.length_ms === null ? null : clock(part.length_ms),
              );
              return part.bytes === 0 ? null : (
                <button
                  key={part.after_ms}
                  type="button"
                  className="button"
                  disabled={busy}
                  aria-label={`${open ? c.close : c.watch}: ${one.device_name}, ${name}`}
                  onClick={() =>
                    open ? setFilm(null) : void watch(one.id, index)
                  }
                >
                  {name}
                </button>
              );
            })}
          {manage && asked !== one.id && (
            <button
              type="button"
              className="button danger"
              disabled={busy}
              aria-label={`${c.remove}: ${one.device_name}, ${moment(one.started_at, true)}`}
              onClick={() => setAsked(one.id)}
            >
              {c.remove}
            </button>
          )}
        </div>
        {asked === one.id && (
          <div role="alert" className="scripts-actions">
            <p>{c.confirm(one.device_name)}</p>
            <button
              type="button"
              className="button danger"
              disabled={busy}
              onClick={() => void remove(one.id)}
            >
              {c.really}
            </button>
            <button
              type="button"
              className="button"
              disabled={busy}
              onClick={() => setAsked(null)}
            >
              {c.cancel}
            </button>
          </div>
        )}
        {film?.recording === one.id && (
          <video
            className="recording-film"
            src={film.url}
            controls
            autoPlay
            muted
            aria-label={c.film(one.device_name)}
          />
        )}
      </li>
    );
  };
  return (
    <section className="panel scripts-panel" aria-labelledby="recordings-title">
      <div className="panel-heading">
        <div className="panel-title">
          <Icon name="monitor" />
          <h2 id="recordings-title">{c.title}</h2>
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
      {busy && <p className="loading-line">{t.loading}</p>}
      {!live.value && !live.error && (
        <p className="loading-line">{t.loading}</p>
      )}
      {live.value?.length === 0 && <p className="muted">{c.none}</p>}
      {live.value && live.value.length > 0 && (
        <ul className="scripts-list">{live.value.map(entry)}</ul>
      )}
    </section>
  );
}
