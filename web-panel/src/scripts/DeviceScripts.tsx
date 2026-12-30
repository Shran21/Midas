import {
  type FormEvent,
  useCallback,
  useEffect,
  useId,
  useRef,
  useState,
} from "react";
import { ApiError, api, type DeviceSummary } from "../api";
import { moment } from "../devices/labels";
import { useLive } from "../devices/useLive";
import { editorFocus } from "../editorFocus";
import { Icon } from "../Icon";
import type { Copy, Language } from "../i18n";
import { errorText } from "../SignIn";
import { languageNames, scriptCopy } from "./copy";
import {
  open,
  type RunView,
  runsOn,
  runValues,
  type ScriptLanguage,
  succeeded,
} from "./model";

type Props = {
  tenant: string;
  device: DeviceSummary;
  t: Copy;
  language: Language;
  csrf: string;
  changes: number;
  fail: (error: unknown) => boolean;
  confirmIdentity: (force?: boolean, margin?: number) => Promise<string>;
};

/** Seconds a passkey confirmation must still hold when the server signs the run. */
const RUN_MARGIN = 60;
const POLL = 1000;
const WAITING_POLL = 15_000;

/** Runs a library script on this device and shows what earlier ones did. */
export function DeviceScripts(props: Props) {
  const { tenant, device, t, language, changes, fail } = props;
  const c = scriptCopy[language];
  const loadRuns = useCallback(
    () => api.scriptRuns(tenant, device.id),
    [tenant, device.id],
  );
  const runs = useLive(loadRuns, changes, fail);
  const [shown, setShown] = useState<string | null>(null);
  const reload = runs.reload;
  const settled = useCallback(() => void reload(), [reload]);
  return (
    <section className="panel scripts-panel" aria-labelledby="run-title">
      <div className="panel-heading">
        <div className="panel-title">
          <Icon name="script" />
          <h2 id="run-title">{c.title}</h2>
        </div>
      </div>
      {!device.capabilities.includes("scripts.run") ? (
        <p className="notice" role="status">
          {c.off}
        </p>
      ) : !device.online ? (
        <p className="notice" role="status">
          {c.offline}
        </p>
      ) : (
        <Start
          {...props}
          onStarted={(run) => {
            setShown(run.id);
            settled();
          }}
        />
      )}
      {shown && (
        <Run
          key={shown}
          {...props}
          run={shown}
          onSettled={settled}
          onClose={() => setShown(null)}
        />
      )}
      <h3>{c.recent}</h3>
      {runs.error ? (
        <p role="alert" className="form-error">
          {errorText(runs.error, t)}
        </p>
      ) : null}
      {runs.value?.length === 0 && <p className="muted">{c.noRuns}</p>}
      {runs.value && runs.value.length > 0 && (
        <ul className="scripts-list">
          {runs.value.map((run) => (
            <li key={run.id}>
              <div>
                <strong>{run.name}</strong>
                <span
                  className={succeeded(run) ? "check-state ok" : "check-state"}
                >
                  {c.status(run)}
                </span>
                <small className="muted">
                  {c.version(run.version)} · {moment(run.created_at, language)}
                  {run.operator && ` · ${run.operator}`}
                  {run.alert_id && ` · ${c.forAlert}`}
                </small>
              </div>
              <button
                type="button"
                className="button"
                aria-label={`${c.details}: ${run.name}, ${moment(run.created_at, language)}`}
                aria-pressed={shown === run.id}
                onClick={() => setShown(run.id)}
              >
                {c.details}
              </button>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

function Start({
  tenant,
  device,
  t,
  language,
  changes,
  fail,
  confirmIdentity,
  onStarted,
}: Props & { onStarted: (run: RunView) => void }) {
  const c = scriptCopy[language];
  const id = useId();
  const load = useCallback(
    () => api.runnableScripts(tenant, device.id),
    [tenant, device.id],
  );
  const live = useLive(load, changes, fail);
  const [chosen, setChosen] = useState("");
  const [entered, setEntered] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const scripts = (live.value ?? []).filter((script) =>
    runsOn(script.language as ScriptLanguage, device.platform),
  );
  const script = scripts.find((item) => item.id === chosen);
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (!script || busy) return;
    const { values, missing } = runValues(script.parameters, entered);
    if (missing.length > 0) {
      setError(c.missing(missing.join(", ")));
      return;
    }
    setBusy(true);
    setError(null);
    try {
      const csrf = await confirmIdentity(false, RUN_MARGIN);
      const run = await api.runScript(
        tenant,
        device.id,
        { script: script.id, version: script.version, parameters: values },
        csrf,
      );
      // Secret values do not stay on the page.
      setEntered({});
      onStarted(run);
    } catch (failure) {
      if (!fail(failure))
        setError(
          failure instanceof ApiError &&
            failure.code === "fresh_passkey_required"
            ? c.confirm
            : failure instanceof ApiError && failure.code === "conflict"
              ? c.busy
              : failure instanceof ApiError && failure.code === "device_offline"
                ? c.offline
                : errorText(failure, t),
        );
    } finally {
      setBusy(false);
    }
  };
  if (live.error)
    return (
      <p role="alert" className="form-error">
        {errorText(live.error, t)}
      </p>
    );
  if (!live.value) return <p className="loading-line">{t.loading}</p>;
  if (scripts.length === 0) return <p className="muted">{c.none}</p>;
  return (
    <form
      ref={editorFocus}
      className="scripts-editor"
      onSubmit={(event) => void submit(event)}
    >
      <fieldset disabled={busy}>
        <p>
          <strong>{c.target(device.name)}</strong>
        </p>
        <label className="field">
          <span>{c.choose}</span>
          <select
            value={chosen}
            required
            onChange={(event) => {
              setChosen(event.target.value);
              setEntered({});
              setError(null);
            }}
          >
            <option value="">—</option>
            {scripts.map((item) => (
              <option key={item.id} value={item.id}>
                {item.name} ({languageNames[item.language]},{" "}
                {c.version(item.version)})
              </option>
            ))}
          </select>
        </label>
        {script?.description && <p className="muted">{script.description}</p>}
        {script?.parameters.map((parameter) => (
          <label key={parameter.name} className="field">
            <span>
              {parameter.label || parameter.name}
              {!parameter.required && ` (${c.optional})`}
            </span>
            <input
              type={parameter.secret ? "password" : "text"}
              autoComplete="off"
              value={entered[parameter.name] ?? ""}
              required={parameter.required && !parameter.default}
              placeholder={
                parameter.default ? c.byDefault(parameter.default) : undefined
              }
              onChange={(event) =>
                setEntered({ ...entered, [parameter.name]: event.target.value })
              }
            />
          </label>
        ))}
        <p id={`${id}-account`} className="field-hint">
          {c.account}
        </p>
        {error && (
          <p role="alert" className="form-error">
            {error}
          </p>
        )}
        <button
          type="submit"
          className="button primary"
          disabled={!script}
          aria-describedby={`${id}-account`}
        >
          {busy ? c.starting : c.run}
        </button>
      </fieldset>
    </form>
  );
}

function Run({
  tenant,
  device,
  t,
  language,
  csrf,
  fail,
  run,
  onSettled,
  onClose,
}: Props & { run: string; onSettled: () => void; onClose: () => void }) {
  const c = scriptCopy[language];
  const id = useId();
  const [view, setView] = useState<RunView | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [stopping, setStopping] = useState(false);
  const heading = useRef<HTMLHeadingElement>(null);
  const latest = useRef({ fail, onSettled });
  latest.current = { fail, onSettled };
  useEffect(() => heading.current?.focus(), []);
  useEffect(() => {
    let active = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let followed = false;
    let waiting = false;
    const poll = async () => {
      try {
        const next = await api.scriptRun(tenant, device.id, run);
        if (!active) return;
        setView(next);
        setError(null);
        waiting = next.status === "waiting";
        if (!open(next.status)) {
          if (followed) latest.current.onSettled();
          return;
        }
        followed = true;
      } catch (failure) {
        if (!active || latest.current.fail(failure)) return;
        setError(failure);
      }
      timer = setTimeout(() => void poll(), waiting ? WAITING_POLL : POLL);
    };
    void poll();
    return () => {
      active = false;
      clearTimeout(timer);
    };
  }, [tenant, device.id, run]);
  const stop = async () => {
    setStopping(true);
    try {
      await api.cancelScriptRun(tenant, device.id, run, csrf);
    } catch (failure) {
      // The script may have ended meanwhile; the next poll shows it.
      setStopping(false);
      if (
        !(failure instanceof ApiError && failure.status === 409) &&
        !fail(failure)
      )
        setError(failure);
    }
  };
  return (
    <section className="scripts-run" aria-labelledby={`${id}-title`}>
      <h3 id={`${id}-title`} ref={heading} tabIndex={-1}>
        {view ? `${view.name} · ${c.version(view.version)}` : t.loading}
      </h3>
      {error ? (
        <p role="alert" className="form-error">
          {errorText(error, t)}
        </p>
      ) : null}
      {view && (
        <>
          <p role="status">
            <strong>{c.status(view)}</strong>
          </p>
          <dl className="unattended-status">
            <div>
              <dt>{c.started}</dt>
              <dd>{moment(view.created_at, language)}</dd>
            </div>
            {view.due_at !== null && (
              <div>
                <dt>{c.due}</dt>
                <dd>{moment(view.due_at, language)}</dd>
              </div>
            )}
            {view.status === "waiting" && (
              <div>
                <dt>{c.expires}</dt>
                <dd>{moment(view.expires_at, language)}</dd>
              </div>
            )}
            {view.operator && (
              <div>
                <dt>{c.startedBy}</dt>
                <dd>{view.operator}</dd>
              </div>
            )}
            {view.identity && (
              <div>
                <dt>{c.ranAs}</dt>
                <dd>{view.identity}</dd>
              </div>
            )}
            {view.parameters.map((parameter) => (
              <div key={parameter.name}>
                <dt>{parameter.name}</dt>
                <dd>{parameter.secret ? c.hidden : parameter.value}</dd>
              </div>
            ))}
          </dl>
          {view.output && (
            <>
              <h4>{c.output}</h4>
              {/* biome-ignore lint/a11y/noNoninteractiveTabindex: long output scrolls with the keyboard */}
              <pre className="scripts-output" tabIndex={0}>
                {view.output}
              </pre>
            </>
          )}
          {view.errors && (
            <>
              <h4>{c.errors}</h4>
              {/* biome-ignore lint/a11y/noNoninteractiveTabindex: long output scrolls with the keyboard */}
              <pre className="scripts-output" tabIndex={0}>
                {view.errors}
              </pre>
            </>
          )}
          {!open(view.status) && !view.output && !view.errors && (
            <p className="muted">
              {view.output_removed ? c.outputRemoved : c.noOutput}
            </p>
          )}
          {view.truncated && <p className="notice">{c.truncated}</p>}
        </>
      )}
      <div className="scripts-actions">
        {view && open(view.status) && (
          <button
            type="button"
            className="button"
            disabled={stopping}
            onClick={() => void stop()}
          >
            {stopping
              ? c.stopping
              : view.status === "waiting"
                ? c.withdraw
                : c.stop}
          </button>
        )}
        <button type="button" className="button" onClick={onClose}>
          {c.close}
        </button>
      </div>
    </section>
  );
}
