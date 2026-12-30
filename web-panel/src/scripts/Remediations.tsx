import { type FormEvent, useCallback, useEffect, useState } from "react";
import { ApiError, api, type Group } from "../api";
import { alertTitle } from "../devices/labels";
import { useLive } from "../devices/useLive";
import { editorFocus } from "../editorFocus";
import { Icon } from "../Icon";
import type { Copy, Language } from "../i18n";
import { errorText } from "../SignIn";
import { scriptCopy } from "./copy";
import { runValues, type ScriptSummary, type VersionView } from "./model";
import {
  ANSWERED,
  DELAYS,
  LIMITS,
  PAUSES,
  type Remediation,
  remediationCopy,
} from "./remediation";

type Props = {
  tenant: string;
  t: Copy;
  language: Language;
  csrf: string;
  changes: number;
  fail: (error: unknown) => boolean;
  confirmIdentity: (force?: boolean, margin?: number) => Promise<string>;
};

/** The scripts that answer the customer's alerts, and adding a new rule. */
export function Remediations(props: Props) {
  const { tenant, t, language, csrf, changes, fail, confirmIdentity } = props;
  const c = remediationCopy[language];
  const s = scriptCopy[language];
  const load = useCallback(() => api.remediations(tenant), [tenant]);
  const live = useLive(load, changes, fail);
  const [creating, setCreating] = useState(false);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{
    error: boolean;
    text: string;
  } | null>(null);
  const change = async (done: string, work: () => Promise<void>) => {
    setBusy(true);
    setMessage(null);
    try {
      await work();
      setMessage({ error: false, text: done });
      await live.reload();
    } catch (error) {
      if (!fail(error)) setMessage({ error: true, text: errorText(error, t) });
    } finally {
      setBusy(false);
    }
  };
  const flip = (rule: Remediation) =>
    change(rule.enabled ? c.switchedOff : c.switchedOn, async () => {
      // Turning off never waits for a passkey.
      const token = rule.enabled ? csrf : await confirmIdentity();
      await api.switchRemediation(tenant, rule.id, !rule.enabled, token);
    });
  return (
    <section
      className="panel scripts-panel"
      aria-labelledby="remediations-title"
    >
      <div className="panel-heading">
        <div className="panel-title">
          <Icon name="alert" />
          <h2 id="remediations-title">{c.title}</h2>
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
            {c.create}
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
      {creating && (
        <NewRule
          {...props}
          onClose={() => setCreating(false)}
          onCreated={() => {
            setCreating(false);
            setMessage({ error: false, text: c.saved });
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
      {live.value?.length === 0 && <p className="muted">{c.empty}</p>}
      {live.value && live.value.length > 0 && (
        <ul className="scripts-list">
          {live.value.map((rule) => {
            const named = `${alertTitle(rule.alert_kind, language)}: ${rule.script}`;
            return (
              <li key={rule.id}>
                <div>
                  <strong>{named}</strong>
                  {(rule.archived || !rule.enabled) && (
                    <span className="count-badge">
                      {rule.archived ? c.archived : c.off}
                    </span>
                  )}
                  <small className="muted">
                    {rule.scope === null ? c.whole : c.group(rule.scope)} ·{" "}
                    {s.version(rule.version)} · {rule.operator} ·{" "}
                    {c.used(rule.runs, rule.failed)}
                  </small>
                  <small className="muted">
                    {c.severity.toLocaleLowerCase(language)} {c[rule.severity]}{" "}
                    ·{" "}
                    {c.limits(
                      rule.max_runs,
                      s.duration(rule.pause_seconds),
                      rule.hourly,
                    )}
                    {rule.outside_window &&
                      ` · ${c.outside.toLocaleLowerCase(language)}`}
                  </small>
                </div>
                <div className="scripts-actions">
                  <button
                    type="button"
                    className="button"
                    disabled={busy}
                    aria-label={`${rule.enabled ? c.switchOff : c.switchOn}, ${named}`}
                    onClick={() => void flip(rule)}
                  >
                    {rule.enabled ? c.switchOff : c.switchOn}
                  </button>
                  <button
                    type="button"
                    className="button"
                    disabled={busy}
                    aria-label={`${c.remove}, ${named}`}
                    onClick={() =>
                      void change(c.removed, () =>
                        api.removeRemediation(tenant, rule.id, csrf),
                      )
                    }
                  >
                    {c.remove}
                  </button>
                </div>
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}

function NewRule({
  tenant,
  t,
  language,
  fail,
  confirmIdentity,
  onClose,
  onCreated,
}: Props & { onClose: () => void; onCreated: () => void }) {
  const c = remediationCopy[language];
  const s = scriptCopy[language];
  const [choices, setChoices] = useState<{
    scripts: ScriptSummary[];
    groups: Group[];
  } | null>(null);
  const [kind, setKind] = useState<string>(ANSWERED[0]);
  const [severity, setSeverity] = useState<"warning" | "critical">("warning");
  const [group, setGroup] = useState("");
  const [script, setScript] = useState<ScriptSummary | null>(null);
  const [version, setVersion] = useState<VersionView | null>(null);
  const [entered, setEntered] = useState<Record<string, string>>({});
  const [delay, setDelay] = useState(300);
  const [runs, setRuns] = useState(1);
  const [pause, setPause] = useState(21_600);
  const [hourly, setHourly] = useState("20");
  const [outside, setOutside] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // biome-ignore lint/correctness/useExhaustiveDependencies: the choices are read once per form
  useEffect(() => {
    let active = true;
    Promise.all([api.scripts(tenant), api.groups(tenant)]).then(
      ([scripts, groups]) => {
        if (active)
          setChoices({
            scripts: scripts.filter((item) => !item.archived),
            groups,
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
  const parameters = version?.parameters ?? [];
  // A secret is never stored, so a script that needs one cannot wait for an alert.
  const secret = parameters.some((item) => item.secret && item.required);
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (!script || !version || busy || secret) return;
    const { values, missing } = runValues(parameters, entered);
    if (missing.length > 0) {
      setError(s.missing(missing.join(", ")));
      return;
    }
    setBusy(true);
    setError(null);
    try {
      const csrf = await confirmIdentity();
      await api.createRemediation(
        tenant,
        {
          alert_kind: kind,
          severity,
          level: group ? "group" : "tenant",
          scope: group || tenant,
          script: script.id,
          version: script.version,
          parameters: values,
          delay_seconds: delay,
          max_runs: runs,
          pause_seconds: pause,
          hourly: Number(hourly),
          outside_window: outside,
        },
        csrf,
      );
      onCreated();
    } catch (failure) {
      if (!fail(failure))
        setError(
          failure instanceof ApiError &&
            failure.code === "fresh_passkey_required"
            ? s.confirm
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
        <legend className="sr-only">{c.create}</legend>
        <div className="scripts-row">
          <label className="field">
            <span>{c.alert}</span>
            <select
              value={kind}
              onChange={(event) => setKind(event.target.value)}
            >
              {ANSWERED.map((item) => (
                <option key={item} value={item}>
                  {alertTitle(item, language)}
                </option>
              ))}
            </select>
          </label>
          <label className="field">
            <span>{c.severity}</span>
            <select
              value={severity}
              onChange={(event) =>
                setSeverity(event.target.value as "warning" | "critical")
              }
            >
              <option value="warning">{c.warning}</option>
              <option value="critical">{c.critical}</option>
            </select>
          </label>
          <label className="field">
            <span>{c.scope}</span>
            <select
              value={group}
              onChange={(event) => setGroup(event.target.value)}
            >
              <option value="">{c.whole}</option>
              {choices.groups.map((item) => (
                <option key={item.id} value={item.id}>
                  {c.group(item.name)}
                </option>
              ))}
            </select>
          </label>
        </div>
        <label className="field">
          <span>{s.choose}</span>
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
                {item.name} ({s.version(item.version)})
              </option>
            ))}
          </select>
        </label>
        {secret && <p className="notice">{s.secretJob}</p>}
        {parameters
          .filter((parameter) => !parameter.secret)
          .map((parameter) => (
            <label key={parameter.name} className="field">
              <span>
                {parameter.label || parameter.name}
                {!parameter.required && ` (${s.optional})`}
              </span>
              <input
                autoComplete="off"
                value={entered[parameter.name] ?? ""}
                required={parameter.required && !parameter.default}
                placeholder={
                  parameter.default ? s.byDefault(parameter.default) : undefined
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
        <div className="scripts-row">
          <label className="field">
            <span>{c.delay}</span>
            <select
              value={delay}
              onChange={(event) => setDelay(Number(event.target.value))}
            >
              {DELAYS.map((seconds) => (
                <option key={seconds} value={seconds}>
                  {seconds === 0
                    ? c.atOnce
                    : seconds < 3600
                      ? c.minutes(seconds / 60)
                      : s.duration(seconds)}
                </option>
              ))}
            </select>
          </label>
          <label className="field">
            <span>{c.maxRuns}</span>
            <select
              value={runs}
              onChange={(event) => setRuns(Number(event.target.value))}
            >
              {LIMITS.map((count) => (
                <option key={count} value={count}>
                  {count}
                </option>
              ))}
            </select>
          </label>
          <label className="field">
            <span>{c.pause}</span>
            <select
              value={pause}
              onChange={(event) => setPause(Number(event.target.value))}
            >
              {PAUSES.map((seconds) => (
                <option key={seconds} value={seconds}>
                  {s.duration(seconds)}
                </option>
              ))}
            </select>
          </label>
          <label className="field">
            <span>{c.hourly}</span>
            <input
              type="number"
              min={1}
              max={1000}
              required
              value={hourly}
              onChange={(event) => setHourly(event.target.value)}
            />
          </label>
        </div>
        <label className="scripts-check">
          <input
            type="checkbox"
            checked={outside}
            onChange={(event) => setOutside(event.target.checked)}
          />
          {c.outside}
        </label>
        <p className="field-hint">{s.account}</p>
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
            {busy ? s.saving : c.create}
          </button>
          <button type="button" className="button" onClick={onClose}>
            {s.cancel}
          </button>
        </div>
      </fieldset>
    </form>
  );
}
