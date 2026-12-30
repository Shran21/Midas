import { useCallback, useEffect, useRef, useState } from "react";
import { api } from "../api";
import { moment } from "../devices/labels";
import { Icon } from "../Icon";
import type { Copy, Language } from "../i18n";
import { errorText } from "../SignIn";
import { auditCopy } from "./copy";
import {
  type AuditFilter,
  type AuditPage,
  type AuditRecord,
  type AuditState,
  auditQuery,
  emptyFilter,
  PAGE,
  pairs,
  verdict,
} from "./model";

type Props = {
  /** Without a customer it is the platform's own log. */
  tenant: string | null;
  t: Copy;
  language: Language;
  csrf: string;
  fail: (error: unknown) => boolean;
};

export function AuditView(props: Props) {
  return (
    <div className="access-sections">
      <Integrity {...props} />
      <Entries {...props} />
    </div>
  );
}

function Integrity({ tenant, t, language, csrf, fail }: Props) {
  const c = auditCopy[language];
  const [busy, setBusy] = useState(false);
  const [state, setState] = useState<AuditState | null>(null);
  const [error, setError] = useState<unknown>(null);
  const verify = async () => {
    setBusy(true);
    setError(null);
    try {
      setState(await api.verifyAudit(tenant, csrf));
    } catch (problem) {
      if (!fail(problem)) setError(problem);
    } finally {
      setBusy(false);
    }
  };
  const result = state && verdict(state);
  const bad = result === "broken" || result === "contradicted";
  return (
    <section className="panel scripts-panel" aria-labelledby="audit-integrity">
      <div className="panel-heading">
        <div className="panel-title">
          <Icon name="shield" />
          <h2 id="audit-integrity">{c.verifyTitle}</h2>
        </div>
        <button
          type="button"
          className="button secondary"
          disabled={busy}
          onClick={verify}
        >
          {busy ? c.verifying : c.verify}
        </button>
      </div>
      <p className="panel-description">{c.verifyHint}</p>
      {error ? (
        <p role="alert" className="form-error">
          {errorText(error, t)}
        </p>
      ) : null}
      {state && result && (
        <div className="audit-result">
          <p
            role={bad ? "alert" : "status"}
            className={bad ? "form-error" : "notice"}
          >
            {c.verdicts[result]}{" "}
            {state.first_invalid !== null && c.invalidAt(state.first_invalid)}
          </p>
          <ul className="audit-facts">
            <li>{c.entries(state.length.toLocaleString(language))}</li>
            <li>
              {state.checkpoint
                ? c.checkpoint(
                    state.checkpoint.number,
                    moment(state.checkpoint.created_at, language) ?? "",
                    state.checkpoint.length,
                  )
                : c.noCheckpoint}
            </li>
            {state.copies.map((copy) => (
              <li key={copy.sink}>
                {c.sinks[copy.sink]}:{" "}
                {copy.number !== null && copy.delivered_at !== null
                  ? c.supplied(
                      copy.number,
                      moment(copy.delivered_at, language) ?? "",
                    )
                  : c.never}
                {copy.waiting > 0 &&
                  ` · ${c.waiting(copy.waiting)}${copy.error ? ` (${copy.error})` : ""}`}
              </li>
            ))}
          </ul>
        </div>
      )}
    </section>
  );
}

function Entries({ tenant, t, language, csrf, fail }: Props) {
  const c = auditCopy[language];
  const [filter, setFilter] = useState<AuditFilter>(emptyFilter);
  const [page, setPage] = useState<AuditPage | null>(null);
  const [more, setMore] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const current = useRef(0);
  const load = useCallback(
    async (before: number | null) => {
      const turn = ++current.current;
      setBusy(true);
      setError(null);
      try {
        const next = await api.audit(tenant, auditQuery(filter, before), csrf);
        if (turn !== current.current) return;
        setMore(next.records.length === PAGE);
        setPage((shown) =>
          before === null || !shown
            ? next
            : {
                records: [...shown.records, ...next.records],
                operators: { ...shown.operators, ...next.operators },
                devices: { ...shown.devices, ...next.devices },
              },
        );
      } catch (problem) {
        if (turn === current.current && !fail(problem)) setError(problem);
      } finally {
        if (turn === current.current) setBusy(false);
      }
    },
    [tenant, filter, csrf, fail],
  );
  useEffect(() => {
    void load(null);
    return () => {
      current.current += 1;
    };
  }, [load]);
  const change = (part: Partial<AuditFilter>) =>
    setFilter((before) => ({ ...before, ...part }));
  const name = (names: Record<string, string>, id: string | null) =>
    id === null ? null : (names[id] ?? `${c.unknown} (${id.slice(0, 8)})`);
  const concerned = (record: AuditRecord, names: AuditPage) =>
    [
      name(names.devices, record.device_id),
      record.subject_operator_id !== record.actor_operator_id
        ? name(names.operators, record.subject_operator_id)
        : null,
    ].filter(Boolean);
  const last = page?.records.at(-1);
  return (
    <section className="panel scripts-panel" aria-labelledby="audit-entries">
      <div className="panel-heading">
        <div className="panel-title">
          <Icon name="list" />
          <h2 id="audit-entries">{tenant ? t.audit : t.platformAudit}</h2>
        </div>
      </div>
      <p className="panel-description">
        {tenant ? c.tenantHint : c.platformHint}
      </p>
      <div className="audit-filters">
        <label className="field">
          <span>{c.action}</span>
          <select
            value={filter.action}
            onChange={(event) => change({ action: event.target.value })}
          >
            <option value="">{c.all}</option>
            {Object.entries(c.actions)
              .sort(([, a], [, b]) => a.localeCompare(b, language))
              .map(([id, label]) => (
                <option key={id} value={id}>
                  {label}
                </option>
              ))}
          </select>
        </label>
        <label className="field">
          <span>{c.outcome}</span>
          <select
            value={filter.outcome}
            onChange={(event) => change({ outcome: event.target.value })}
          >
            <option value="">{c.all}</option>
            {Object.entries(c.outcomes).map(([id, label]) => (
              <option key={id} value={id}>
                {label}
              </option>
            ))}
          </select>
        </label>
        <label className="field">
          <span>{c.from}</span>
          <input
            type="date"
            value={filter.from}
            onChange={(event) => change({ from: event.target.value })}
          />
        </label>
        <label className="field">
          <span>{c.to}</span>
          <input
            type="date"
            value={filter.to}
            onChange={(event) => change({ to: event.target.value })}
          />
        </label>
      </div>
      {error ? (
        <p role="alert" className="form-error">
          {errorText(error, t)}
        </p>
      ) : null}
      {!page && !error && <p className="loading-line">{t.loading}</p>}
      {page && page.records.length === 0 && (
        <p className="muted panel-description">{c.empty}</p>
      )}
      {page && page.records.length > 0 && (
        <div className="table-scroll" aria-busy={busy}>
          <table className="device-table audit-table">
            <thead>
              <tr>
                <th>{c.time}</th>
                <th>{c.action}</th>
                <th>{c.actor}</th>
                <th>{c.target}</th>
                <th>{c.details}</th>
              </tr>
            </thead>
            <tbody>
              {page.records.map((record) => (
                <tr key={record.sequence}>
                  <td>
                    {moment(record.occurred_at, language)}
                    <small className="cell-secondary">#{record.sequence}</small>
                  </td>
                  <td>
                    <strong>{c.actions[record.action] ?? record.action}</strong>
                    <small className={`cell-secondary ${record.outcome}`}>
                      {c.outcomes[record.outcome]}
                    </small>
                  </td>
                  <td>
                    {name(page.operators, record.actor_operator_id) ?? c.system}
                    {record.source && (
                      <small className="cell-secondary">
                        {c.source}: {record.source}
                      </small>
                    )}
                  </td>
                  <td>{concerned(record, page).join(" · ") || "–"}</td>
                  <td>
                    {pairs(record.details, c.yes, c.no).map(([key, value]) => (
                      <span key={key} className="audit-detail">
                        <span>{key}</span> {value}
                      </span>
                    ))}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {more && last && (
        <div className="table-footer">
          <button
            type="button"
            className="button secondary"
            disabled={busy}
            onClick={() => void load(last.sequence)}
          >
            {c.older}
          </button>
        </div>
      )}
    </section>
  );
}
