import { type FormEvent, useCallback, useEffect, useState } from "react";
import { ApiError, api, type DeviceSummary } from "../api";
import { moment } from "../devices/labels";
import { useLive } from "../devices/useLive";
import { editorFocus } from "../editorFocus";
import { Icon } from "../Icon";
import type { Copy, Language } from "../i18n";
import { errorText } from "../SignIn";
import { scriptCopy } from "./copy";
import {
  EVERY,
  type Every,
  type JobView,
  jobDevices,
  open,
  type Parameter,
  runValues,
  type ScriptSummary,
  type VersionView,
  WINDOWS,
  windowsFor,
} from "./model";

type Props = {
  tenant: string;
  t: Copy;
  language: Language;
  csrf: string;
  changes: number;
  fail: (error: unknown) => boolean;
  confirmIdentity: (force?: boolean, margin?: number) => Promise<string>;
};

/** Seconds a passkey confirmation must still hold while every device's right is checked. */
const MARGIN = 60;

/** The customer's scheduled scripts, and scheduling a new one. */
export function ScriptJobs(props: Props) {
  const { tenant, t, language, csrf, changes, fail } = props;
  const c = scriptCopy[language];
  const load = useCallback(() => api.scriptJobs(tenant), [tenant]);
  const live = useLive(load, changes, fail);
  const [creating, setCreating] = useState(false);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{
    error: boolean;
    text: string;
  } | null>(null);
  const cancel = async (job: JobView) => {
    setBusy(true);
    setMessage(null);
    try {
      await api.cancelScriptJob(tenant, job.id, csrf);
      setMessage({ error: false, text: c.jobCancelled });
      await live.reload();
    } catch (error) {
      if (!fail(error)) setMessage({ error: true, text: errorText(error, t) });
    } finally {
      setBusy(false);
    }
  };
  return (
    <section className="panel scripts-panel" aria-labelledby="jobs-title">
      <div className="panel-heading">
        <div className="panel-title">
          <Icon name="clock" />
          <h2 id="jobs-title">{c.jobs}</h2>
        </div>
        {!creating && (
          <button
            type="button"
            className="button primary"
            onClick={() => {
              setMessage(null);
              setCreating(true);
            }}
          >
            {c.newJob}
          </button>
        )}
      </div>
      <p className="panel-description">{c.jobsHint}</p>
      {message && (
        <p
          role={message.error ? "alert" : "status"}
          className={message.error ? "form-error" : "notice"}
        >
          {message.text}
        </p>
      )}
      {creating && (
        <NewJob
          {...props}
          onClose={() => setCreating(false)}
          onCreated={() => {
            setCreating(false);
            setMessage({ error: false, text: c.jobSaved });
            void live.reload();
          }}
        />
      )}
      {live.error ? (
        <p role="alert" className="form-error">
          {errorText(live.error, t)}
        </p>
      ) : null}
      {!live.value && !live.error && (
        <p className="loading-line">{t.loading}</p>
      )}
      {live.value?.length === 0 && <p className="muted">{c.noJobs}</p>}
      {live.value && live.value.length > 0 && (
        <ul className="scripts-list">
          {live.value.map((job) => (
            <li key={job.id}>
              <div>
                <strong>{job.name}</strong>
                <span className="count-badge">
                  {job.cancelled
                    ? c.jobStopped
                    : job.next_at
                      ? c.repeat[job.every]
                      : job.devices.some(
                            (device) =>
                              device.status === null || open(device.status),
                          )
                        ? c.jobOpen
                        : c.jobDone}
                </span>
                <small className="muted">
                  {c.version(job.version)} · {job.operator}
                  {job.next_at !== null &&
                    ` · ${c.next}: ${moment(job.next_at, language)}`}
                </small>
                <ul className="scripts-devices">
                  {job.devices.map((device) => (
                    <li key={device.id}>
                      {device.name}:{" "}
                      {device.status ? c.jobStatus[device.status] : c.notDue}
                    </li>
                  ))}
                </ul>
              </div>
              {!job.cancelled &&
                (job.next_at !== null ||
                  job.devices.some(
                    (device) => device.status === "waiting",
                  )) && (
                  <button
                    type="button"
                    className="button"
                    disabled={busy}
                    aria-label={`${c.cancelJob}: ${job.name}`}
                    onClick={() => void cancel(job)}
                  >
                    {c.cancelJob}
                  </button>
                )}
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

function NewJob({
  tenant,
  t,
  language,
  fail,
  confirmIdentity,
  onClose,
  onCreated,
}: Props & { onClose: () => void; onCreated: () => void }) {
  const c = scriptCopy[language];
  const [choices, setChoices] = useState<{
    scripts: ScriptSummary[];
    devices: DeviceSummary[];
  } | null>(null);
  const [script, setScript] = useState<ScriptSummary | null>(null);
  const [version, setVersion] = useState<VersionView | null>(null);
  const [entered, setEntered] = useState<Record<string, string>>({});
  const [picked, setPicked] = useState<string[]>([]);
  const [start, setStart] = useState("");
  const [every, setEvery] = useState<Every>("once");
  const [wait, setWait] = useState<number>(86_400);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // biome-ignore lint/correctness/useExhaustiveDependencies: the choices are read once per form
  useEffect(() => {
    let active = true;
    Promise.all([api.scripts(tenant), api.devices(tenant)]).then(
      ([scripts, devices]) => {
        if (active)
          setChoices({
            scripts: scripts.filter((item) => !item.archived),
            devices,
          });
      },
      (failure) => {
        if (active && !fail(failure)) setError(errorText(failure, t));
      },
    );
    return () => {
      active = false;
    };
  }, [tenant]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: only another script loads another version
  useEffect(() => {
    let active = true;
    setVersion(null);
    setEntered({});
    setPicked([]);
    if (script)
      api.scriptVersion(tenant, script.id, script.version).then(
        (loaded) => {
          if (active) setVersion(loaded);
        },
        (failure) => {
          if (active && !fail(failure)) setError(errorText(failure, t));
        },
      );
    return () => {
      active = false;
    };
  }, [tenant, script]);
  const devices =
    script && choices ? jobDevices(choices.devices, script.language) : [];
  const parameters: Parameter[] = version?.parameters ?? [];
  // A secret is never stored, so a script that needs one cannot wait for its time.
  const secret = parameters.some((item) => item.secret && item.required);
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (!script || !version || busy || secret) return;
    const { values, missing } = runValues(parameters, entered);
    if (missing.length > 0) {
      setError(c.missing(missing.join(", ")));
      return;
    }
    if (picked.length === 0) {
      setError(c.noDevice);
      return;
    }
    const at = start ? Math.floor(new Date(start).getTime() / 1000) : null;
    if (at !== null && !(at >= Date.now() / 1000 - 60)) {
      setError(c.past);
      return;
    }
    setBusy(true);
    setError(null);
    try {
      const csrf = await confirmIdentity(false, MARGIN);
      await api.createScriptJob(
        tenant,
        {
          script: script.id,
          version: script.version,
          parameters: values,
          devices: picked,
          ...(at === null ? {} : { starts_at: at }),
          every,
          zone: Intl.DateTimeFormat().resolvedOptions().timeZone,
          window_seconds: wait,
        },
        csrf,
      );
      onCreated();
    } catch (failure) {
      if (!fail(failure))
        setError(
          failure instanceof ApiError &&
            failure.code === "fresh_passkey_required"
            ? c.confirm
            : errorText(failure, t),
        );
    } finally {
      setBusy(false);
    }
  };
  if (!choices)
    return error ? (
      <p role="alert" className="form-error">
        {error}
      </p>
    ) : (
      <p className="loading-line">{t.loading}</p>
    );
  return (
    <form
      ref={editorFocus}
      className="scripts-editor scripts-run"
      onSubmit={(event) => void submit(event)}
    >
      <fieldset disabled={busy}>
        <legend className="sr-only">{c.newJob}</legend>
        <label className="field">
          <span>{c.choose}</span>
          <select
            value={script?.id ?? ""}
            required
            onChange={(event) => {
              setError(null);
              setScript(
                choices.scripts.find(
                  (item) => item.id === event.target.value,
                ) ?? null,
              );
            }}
          >
            <option value="">—</option>
            {choices.scripts.map((item) => (
              <option key={item.id} value={item.id}>
                {item.name} ({c.version(item.version)})
              </option>
            ))}
          </select>
        </label>
        {secret && <p className="notice">{c.secretJob}</p>}
        {parameters
          .filter((parameter) => !parameter.secret)
          .map((parameter) => (
            <label key={parameter.name} className="field">
              <span>
                {parameter.label || parameter.name}
                {!parameter.required && ` (${c.optional})`}
              </span>
              <input
                autoComplete="off"
                value={entered[parameter.name] ?? ""}
                required={parameter.required && !parameter.default}
                placeholder={
                  parameter.default ? c.byDefault(parameter.default) : undefined
                }
                onChange={(event) =>
                  setEntered({
                    ...entered,
                    [parameter.name]: event.target.value,
                  })
                }
              />
            </label>
          ))}
        {script && (
          <fieldset className="scripts-parameters">
            <legend>{c.devices(picked.length)}</legend>
            {devices.length === 0 ? (
              <p className="muted">{c.noDevices}</p>
            ) : (
              <>
                <button
                  type="button"
                  className="button"
                  onClick={() =>
                    setPicked(
                      picked.length === devices.length
                        ? []
                        : devices.map((device) => device.id),
                    )
                  }
                >
                  {picked.length === devices.length ? c.pickNone : c.pickAll}
                </button>
                <div className="scripts-choices">
                  {devices.map((device) => (
                    <label key={device.id} className="scripts-check">
                      <input
                        type="checkbox"
                        checked={picked.includes(device.id)}
                        onChange={(event) =>
                          setPicked(
                            event.target.checked
                              ? [...picked, device.id]
                              : picked.filter((id) => id !== device.id),
                          )
                        }
                      />
                      {device.name}
                    </label>
                  ))}
                </div>
              </>
            )}
          </fieldset>
        )}
        <div className="scripts-row">
          <label className="field">
            <span>{c.startsAt}</span>
            <input
              type="datetime-local"
              value={start}
              onChange={(event) => setStart(event.target.value)}
            />
          </label>
          <label className="field">
            <span>{c.repeats}</span>
            <select
              value={every}
              onChange={(event) => {
                const next = event.target.value as Every;
                setEvery(next);
                if (!windowsFor(next).includes(wait)) setWait(WINDOWS[0]);
              }}
            >
              {EVERY.map((item) => (
                <option key={item} value={item}>
                  {c.repeat[item]}
                </option>
              ))}
            </select>
          </label>
          <label className="field">
            <span>{c.waitsFor}</span>
            <select
              value={wait}
              onChange={(event) => setWait(Number(event.target.value))}
            >
              {windowsFor(every).map((seconds) => (
                <option key={seconds} value={seconds}>
                  {c.duration(seconds)}
                </option>
              ))}
            </select>
          </label>
        </div>
        <p className="field-hint">{c.startHint}</p>
        <p className="field-hint">{c.account}</p>
        {error && (
          <p role="alert" className="form-error">
            {error}
          </p>
        )}
        <div className="scripts-actions">
          <button
            type="submit"
            className="button primary"
            disabled={!version || secret}
          >
            {busy ? c.saving : c.schedule}
          </button>
          <button type="button" className="button" onClick={onClose}>
            {c.cancel}
          </button>
        </div>
      </fieldset>
    </form>
  );
}
