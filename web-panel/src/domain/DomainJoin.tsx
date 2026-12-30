import { type FormEvent, useCallback, useState } from "react";
import { ApiError, api, type DeviceSummary } from "../api";
import { moment } from "../devices/labels";
import { useLive } from "../devices/useLive";
import { Icon } from "../Icon";
import type { Copy, Language } from "../i18n";
import { errorText } from "../SignIn";
import { scriptCopy } from "../scripts/copy";
import { domainCopy } from "./copy";
import {
  COMPUTER_NAME,
  type JoinCheck,
  type JoinPlan,
  suggestedName,
  unitLabel,
} from "./model";

type Props = {
  tenant: string;
  tenantName: string;
  device: DeviceSummary;
  t: Copy;
  language: Language;
  changes: number;
  fail: (error: unknown) => boolean;
  confirmIdentity: (force?: boolean, margin?: number) => Promise<string>;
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
  const live = useLive(load, changes, fail);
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
      {plan?.last && <Result check={plan.last} language={language} />}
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
    <form className="scripts-editor scripts-run" onSubmit={submit}>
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

function Result({ check, language }: { check: JoinCheck; language: Language }) {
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
    </section>
  );
}
