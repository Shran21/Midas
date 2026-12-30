import {
  type FormEvent,
  type ReactNode,
  useCallback,
  useEffect,
  useState,
} from "react";
import { ApiError, api, type DeviceSummary } from "../api";
import { moment } from "../devices/labels";
import { useLive } from "../devices/useLive";
import { editorFocus } from "../editorFocus";
import { Icon } from "../Icon";
import type { Copy, Language } from "../i18n";
import { errorText } from "../SignIn";
import { scriptCopy } from "../scripts/copy";
import { ConfirmDialog } from "../tools/ConfirmDialog";
import { domainCopy } from "./copy";
import {
  CHECK_SECONDS,
  COMPUTER_NAME,
  type Join,
  type JoinCheck,
  type JoinPlan,
  open,
  startable,
  suggestedName,
  takesOver,
  unitLabel,
} from "./model";

type Props = {
  tenant: string;
  tenantName: string;
  device: DeviceSummary;
  t: Copy;
  language: Language;
  csrf: string;
  changes: number;
  fail: (error: unknown) => boolean;
  confirmIdentity: (force?: boolean, margin?: number) => Promise<string>;
  onRestart: () => void;
};

/** Seconds a passkey confirmation must still hold while both devices are asked. */
const MARGIN = 30;

/** What joining this device to the customer's domain would meet. */
export function DomainJoin(props: Props) {
  const { tenant, tenantName, device, t, language, changes, fail } = props;
  const c = domainCopy[language];
  const load = useCallback(
    () => api.joinPlan(tenant, device.id),
    [tenant, device.id],
  );
  // While a join is under way its next step may come at any moment.
  const live = useLive(load, changes, fail, 15_000);
  const plan = live.value;
  return (
    <div className="scripts-page">
      <section className="panel scripts-panel" aria-labelledby="domain-title">
        <div className="panel-heading">
          <div className="panel-title">
            <Icon name="building" />
            <h2 id="domain-title">{c.title}</h2>
          </div>
        </div>
        <p className="panel-description">{c.hint}</p>
        {live.error ? (
          <p role="alert" className="form-error">
            {errorText(live.error, t)}
          </p>
        ) : null}
        {plan === undefined && !live.error && (
          <p className="loading-line">{t.loading}</p>
        )}
        {plan === null && <p className="muted">{c.noConnector}</p>}
        {plan && (
          <>
            <dl className="target-facts">
              {[
                [c.customer, tenantName],
                [c.device, device.name],
                [c.domain, plan.domain],
                [c.connector, plan.connector],
              ].map(([name, value]) => (
                <div key={name} className="fact">
                  <dt>{name}</dt>
                  <dd>{value}</dd>
                </div>
              ))}
            </dl>
            {!plan.target_ready && <p className="notice">{c.targetOff}</p>}
            {!plan.connector_ready && (
              <p className="notice">{c.connectorOff}</p>
            )}
            <CheckForm
              {...props}
              plan={plan}
              onChecked={() => void live.reload()}
            />
          </>
        )}
      </section>
      {plan?.last && (
        <Result check={plan.last} language={language}>
          <Start
            {...props}
            plan={plan}
            check={plan.last}
            onStarted={() => void live.reload()}
          />
        </Result>
      )}
      {plan?.join && (
        <JoinState
          {...props}
          join={plan.join}
          onChanged={() => void live.reload()}
        />
      )}
    </div>
  );
}

function CheckForm({
  tenant,
  device,
  t,
  language,
  fail,
  confirmIdentity,
  plan,
  onChecked,
}: Props & { plan: JoinPlan; onChecked: () => void }) {
  const c = domainCopy[language];
  const [unit, setUnit] = useState(plan.last?.unit ?? plan.bases[0] ?? "");
  const [name, setName] = useState(
    plan.last?.name ?? suggestedName(device.name),
  );
  const [units, setUnits] = useState<{
    units: string[];
    truncated: boolean;
  } | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const work = async (job: (csrf: string) => Promise<void>, text?: string) => {
    setBusy(true);
    setError(null);
    try {
      await job(await confirmIdentity(false, MARGIN));
    } catch (failure) {
      if (!fail(failure))
        setError(
          failure instanceof ApiError &&
            failure.code === "fresh_passkey_required"
            ? scriptCopy[language].confirm
            : (text ?? errorText(failure, t)),
        );
    } finally {
      setBusy(false);
    }
  };
  const submit = (event: FormEvent) => {
    event.preventDefault();
    void work(async (csrf) => {
      await api.checkJoin(
        tenant,
        device.id,
        { unit: unit.trim(), name: name.trim() },
        csrf,
      );
      onChecked();
    });
  };
  return (
    <form
      ref={editorFocus}
      className="scripts-editor scripts-run"
      onSubmit={submit}
    >
      <fieldset disabled={busy}>
        <legend className="sr-only">{c.check}</legend>
        <div className="tools-path">
          <label className="field">
            <span>{c.unit}</span>
            <input
              required
              list="domain-units"
              autoComplete="off"
              spellCheck={false}
              maxLength={512}
              value={unit}
              onChange={(event) => setUnit(event.target.value)}
            />
          </label>
          <datalist id="domain-units">
            {(units?.units ?? plan.bases).map((item) => (
              <option key={item} value={item}>
                {unitLabel(item)}
              </option>
            ))}
          </datalist>
          <button
            type="button"
            className="button"
            onClick={() =>
              void work(async (csrf) => {
                setUnits(await api.joinUnits(tenant, device.id, csrf));
              }, c.unitsFailed)
            }
          >
            {c.loadUnits}
          </button>
        </div>
        <p className="field-hint">
          {c.unitHint} {units?.truncated && c.truncated}
        </p>
        <label className="field">
          <span>{c.name}</span>
          <input
            required
            autoComplete="off"
            spellCheck={false}
            maxLength={15}
            pattern={COMPUTER_NAME}
            value={name}
            onChange={(event) => setName(event.target.value)}
          />
        </label>
        {error && (
          <p role="alert" className="form-error">
            {error}
          </p>
        )}
        <div className="scripts-actions">
          <button type="submit" className="button primary">
            {busy ? c.checking : c.check}
          </button>
        </div>
      </fieldset>
    </form>
  );
}

function Result({
  check,
  language,
  children,
}: {
  check: JoinCheck;
  language: Language;
  children: ReactNode;
}) {
  const c = domainCopy[language];
  return (
    <section className="panel scripts-panel" aria-labelledby="domain-result">
      <div className="panel-heading">
        <div className="panel-title">
          <Icon name={check.ready ? "check" : "alert"} />
          <h2 id="domain-result">{check.ready ? c.ready : c.notReady}</h2>
        </div>
      </div>
      <p className="panel-description">
        {c.result}:{" "}
        {c.at(moment(check.created_at, language) ?? "", check.operator)}
      </p>
      <dl className="target-facts">
        {[
          [c.customer, check.customer],
          [c.device, check.device],
          [c.domain, check.domain],
          [c.unit, check.unit],
          [c.name, check.name],
        ].map(([name, value]) => (
          <div key={name} className="fact">
            <dt>{name}</dt>
            <dd>{value}</dd>
          </div>
        ))}
      </dl>
      <ul className="scripts-list">
        {check.items.map((item) => {
          const known = c.items[item.id];
          return (
            <li key={item.id}>
              <div>
                <strong>{known?.name ?? item.id}</strong>
                <span
                  className={
                    item.state === "ok" ? "check-state ok" : "check-state"
                  }
                >
                  {c.states[item.state]}
                </span>
                <small className="muted">
                  {known?.codes[item.code] ?? item.code}
                  {item.detail && `: ${item.detail}`}
                </small>
              </div>
            </li>
          );
        })}
      </ul>
      {children}
    </section>
  );
}

/** Starting a join from the check shown above it. */
function Start({
  tenant,
  device,
  t,
  language,
  fail,
  confirmIdentity,
  plan,
  check,
  onStarted,
}: Props & { plan: JoinPlan; check: JoinCheck; onStarted: () => void }) {
  const c = domainCopy[language];
  const [reuse, setReuse] = useState(false);
  const [asking, setAsking] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [now, setNow] = useState(() => Date.now() / 1000);
  // The check grows old while the page is open.
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now() / 1000), 10_000);
    return () => clearInterval(timer);
  }, []);
  if (!check.ready || open(plan.join)) return null;
  const existing = takesOver(check);
  const start = async () => {
    setBusy(true);
    setError(null);
    try {
      const csrf = await confirmIdentity();
      await api.startJoin(
        tenant,
        device.id,
        { check: check.id, reuse: existing },
        csrf,
      );
      onStarted();
    } catch (failure) {
      if (!fail(failure))
        setError(
          failure instanceof ApiError &&
            failure.code === "fresh_passkey_required"
            ? scriptCopy[language].confirm
            : errorText(failure, t),
        );
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="scripts-editor scripts-run">
      <p className="field-hint">{c.startHint}</p>
      {!plan.connector_creates && <p className="notice">{c.noCreate}</p>}
      {now - check.created_at >= CHECK_SECONDS && (
        <p className="notice">{c.old}</p>
      )}
      {existing && (
        <label className="scripts-check">
          <input
            type="checkbox"
            checked={reuse}
            onChange={(event) => setReuse(event.target.checked)}
          />
          {c.reuse}
        </label>
      )}
      {error && (
        <p role="alert" className="form-error">
          {error}
        </p>
      )}
      <div className="scripts-actions">
        <button
          type="button"
          className="button primary"
          disabled={busy || !startable(plan, now) || (existing && !reuse)}
          onClick={() => setAsking(true)}
        >
          {c.start}
        </button>
      </div>
      {asking && (
        <ConfirmDialog
          question={{
            title: c.confirmTitle,
            text: c.confirmText(device.name, check.name, check.unit),
            action: c.confirm,
          }}
          cancel={c.cancel}
          onAnswer={(yes) => {
            setAsking(false);
            if (yes) void start();
          }}
        />
      )}
    </div>
  );
}

function JoinState({
  tenant,
  device,
  t,
  language,
  csrf,
  fail,
  join,
  onChanged,
  onRestart,
}: Props & { join: Join; onChanged: () => void }) {
  const c = domainCopy[language];
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const withdraw = async () => {
    setBusy(true);
    setError(null);
    try {
      await api.cancelJoin(tenant, device.id, join.id, csrf);
      onChanged();
    } catch (failure) {
      if (!fail(failure)) setError(errorText(failure, t));
    } finally {
      setBusy(false);
    }
  };
  // Refused by the directory or stopped before it was asked, nothing is left there.
  const clean =
    open(join) ||
    join.status === "joined" ||
    (join.status === "failed" &&
      [
        "offline",
        "not_enabled",
        "busy",
        "no_answer",
        "connector",
        "server",
        "directory",
      ].includes(join.reason ?? ""));
  return (
    <section className="panel scripts-panel" aria-labelledby="domain-join">
      <div className="panel-heading">
        <div className="panel-title">
          <Icon name="clock" />
          <h2 id="domain-join">{c.joinTitle}</h2>
        </div>
        {join.status === "provisioned" && (
          <button
            type="button"
            className="button"
            disabled={busy}
            onClick={() => void withdraw()}
          >
            {c.withdraw}
          </button>
        )}
        {["applied", "uncertain"].includes(join.status) &&
          join.returned_at === null && (
            <button type="button" className="button" onClick={onRestart}>
              {c.restart}
            </button>
          )}
      </div>
      <p className="panel-description">
        {join.name} · {join.unit} ·{" "}
        {c.at(moment(join.created_at, language) ?? "", join.operator)}
      </p>
      <p
        role="status"
        className={join.status === "failed" ? "form-error" : "notice"}
      >
        {c.statuses[join.status]}
        {join.reason && `: ${c.reasons[join.reason] ?? join.reason}`}
        {join.error !== null &&
          ` (${c.errors[join.error] ?? c.errorCode(join.error)})`}
      </p>
      {join.kept_until !== null && (
        <p className="muted">
          {c.keptUntil}: {moment(join.kept_until, language)}
        </p>
      )}
      {["applied", "uncertain"].includes(join.status) && (
        <p className="field-hint">
          {join.returned_at === null ? c.restartHint : c.returned}
        </p>
      )}
      {!clean && <p className="muted">{c.leftover}</p>}
      {error && (
        <p role="alert" className="form-error">
          {error}
        </p>
      )}
    </section>
  );
}
