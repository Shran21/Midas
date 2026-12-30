import { type FormEvent, useCallback, useState } from "react";
import { ApiError, api } from "../api";
import { useLive } from "../devices/useLive";
import { editorFocus } from "../editorFocus";
import { Icon } from "../Icon";
import type { Copy, Language } from "../i18n";
import { parts } from "../packages/model";
import { errorText } from "../SignIn";
import { ConfirmDialog } from "../tools/ConfirmDialog";
import { releaseCopy } from "./copy";
import { matchFiles, nextStage, type Stage, stoppable } from "./model";

type Props = {
  t: Copy;
  language: Language;
  changes: number;
  fail: (error: unknown) => boolean;
  confirmIdentity: (force?: boolean, margin?: number) => Promise<string>;
};

/** For the administrators of the platform: which agent goes where. */
export function AgentReleases(props: Props) {
  const { t, language, changes, fail, confirmIdentity } = props;
  const c = releaseCopy[language];
  const load = useCallback(() => api.agentReleases(), []);
  const live = useLive(load, changes, fail);
  const [adding, setAdding] = useState(false);
  const [stopping, setStopping] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{
    error: boolean;
    text: string;
  } | null>(null);
  const move = async (version: string, stage: Stage) => {
    setBusy(true);
    setMessage(null);
    try {
      await api.stageAgentRelease(version, stage, await confirmIdentity());
      setMessage({ error: false, text: c.moved });
    } catch (error) {
      if (!fail(error)) setMessage({ error: true, text: errorText(error, t) });
    } finally {
      await live.reload();
      setBusy(false);
    }
  };
  const off = live.error instanceof ApiError && live.error.status === 503;
  return (
    <section className="panel scripts-panel" aria-labelledby="releases-title">
      <div className="panel-heading">
        <div className="panel-title">
          <Icon name="box" />
          <h2 id="releases-title">{c.title}</h2>
        </div>
        {live.value && !adding && (
          <button
            type="button"
            className="button primary"
            onClick={() => {
              setMessage(null);
              setAdding(true);
            }}
          >
            {c.add}
          </button>
        )}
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
      {off ? (
        <p className="muted">{c.off}</p>
      ) : live.error ? (
        <p role="alert" className="form-error">
          {errorText(live.error, t)}
        </p>
      ) : null}
      {!live.value && !live.error && (
        <p className="loading-line">{t.loading}</p>
      )}
      {adding && (
        <Upload
          {...props}
          onClose={(added) => {
            setAdding(false);
            if (added) setMessage({ error: false, text: c.added });
            void live.reload();
          }}
        />
      )}
      {live.value && live.value.fleet.length > 0 && (
        <>
          <h3>{c.fleet}</h3>
          <ul className="audit-facts">
            {live.value.fleet.map((one) => (
              <li key={`${one.version} ${one.package}`}>
                <strong>{one.version}</strong> · {c.devices(one.devices)}
                {one.package && <span className="muted"> · {one.package}</span>}
                {!one.known && <div className="muted">{c.unknown}</div>}
              </li>
            ))}
          </ul>
        </>
      )}
      {live.value?.releases.length === 0 && <p className="muted">{c.empty}</p>}
      {live.value && live.value.releases.length > 0 && (
        <ul className="scripts-list">
          {live.value.releases.map((one) => {
            const next = nextStage(one.stage);
            const go = next && c.go[next];
            return (
              <li key={one.version}>
                <div>
                  <strong>{one.version}</strong>
                  <span className="count-badge">
                    {one.stopped_reason === "failures"
                      ? c.failures
                      : c.stages[one.stage]}
                  </span>
                  <small className="muted">
                    {[
                      one.files.map((file) => file.name).join(", "),
                      c.returnTo(one.rollback_to),
                    ].join(" · ")}
                  </small>
                  {one.results.length > 0 && (
                    <small>
                      {one.results
                        .map((row) => c.results[row.status](row.devices))
                        .join(" · ")}
                    </small>
                  )}
                  {one.waiting.length > 0 && (
                    <small className="muted">
                      {c.waits(
                        one.waiting
                          .map(
                            (row) =>
                              `${row.devices} ${c.waiting[row.status] ?? row.status}`,
                          )
                          .join(" · "),
                      )}
                    </small>
                  )}
                </div>
                <div className="scripts-actions">
                  {next && go && (
                    <button
                      type="button"
                      className="button"
                      disabled={busy}
                      aria-label={`${go}: ${one.version}`}
                      onClick={() => void move(one.version, next)}
                    >
                      {go}
                    </button>
                  )}
                  {stoppable(one.stage) && (
                    <button
                      type="button"
                      className="button"
                      disabled={busy}
                      aria-label={`${c.stop}: ${one.version}`}
                      onClick={() => setStopping(one.version)}
                    >
                      {c.stop}
                    </button>
                  )}
                </div>
              </li>
            );
          })}
        </ul>
      )}
      {stopping && (
        <ConfirmDialog
          question={{
            title: c.stopAsk(stopping),
            text: c.stopWarning,
            action: c.stop,
          }}
          cancel={c.cancel}
          onAnswer={(yes) => {
            const version = stopping;
            setStopping(null);
            if (yes) void move(version, "stopped");
          }}
        />
      )}
    </section>
  );
}

function Upload({
  t,
  language,
  fail,
  confirmIdentity,
  onClose,
}: Props & { onClose: (added: boolean) => void }) {
  const c = releaseCopy[language];
  const [chosen, setChosen] = useState<File[]>([]);
  const [progress, setProgress] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    const description = chosen.find((file) => file.name.endsWith(".release"));
    const wanted = matchFiles((await description?.text()) ?? "", chosen);
    if (typeof wanted === "string" || "missing" in wanted) {
      setError(
        typeof wanted === "string"
          ? c.problems[wanted]
          : c.problems.missing(wanted.missing),
      );
      return;
    }
    setError(null);
    setProgress("");
    try {
      const csrf = await confirmIdentity();
      await api.addAgentRelease(wanted.signed, csrf);
      for (const { platform, file } of wanted.files)
        for (const [index, [start, end]] of parts(file.size).entries()) {
          await api.addAgentReleasePart(
            wanted.version,
            platform,
            index,
            file.slice(start, end),
            csrf,
          );
          setProgress(
            c.uploading(file.name, Math.floor((end / file.size) * 100)),
          );
        }
      onClose(true);
    } catch (failure) {
      if (!fail(failure))
        setError(
          failure instanceof ApiError && failure.status === 409
            ? c.exists
            : failure instanceof ApiError && failure.status === 400
              ? c.refused
              : errorText(failure, t),
        );
    } finally {
      setProgress(null);
    }
  };
  const busy = progress !== null;
  return (
    <form
      ref={editorFocus}
      className="scripts-editor"
      onSubmit={(event) => void submit(event)}
    >
      <fieldset disabled={busy}>
        <legend className="sr-only">{c.add}</legend>
        <label className="field">
          <span>{c.files}</span>
          <input
            type="file"
            multiple
            required
            accept=".release,.msi,.deb,.rpm"
            onChange={(event) => setChosen([...(event.target.files ?? [])])}
          />
          <small className="muted">{c.filesHint}</small>
        </label>
      </fieldset>
      {error && (
        <p role="alert" className="form-error">
          {error}
        </p>
      )}
      {progress && <p role="status">{progress}</p>}
      <div className="scripts-actions">
        <button type="submit" className="button primary" disabled={busy}>
          {c.upload}
        </button>
        <button
          type="button"
          className="button"
          disabled={busy}
          onClick={() => onClose(false)}
        >
          {c.cancel}
        </button>
      </div>
    </form>
  );
}
