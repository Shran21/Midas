import { type FormEvent, useCallback, useState } from "react";
import { ApiError, api } from "../api";
import { moment } from "../devices/labels";
import { useLive } from "../devices/useLive";
import { Icon } from "../Icon";
import type { Copy, Language } from "../i18n";
import { errorText } from "../SignIn";
import { patchCopy } from "./copy";
import {
  type Approval,
  approvalsOf,
  key,
  type Missing,
  type Overview,
  openPackages,
  size,
  unattended,
} from "./model";

type Props = {
  tenant: string;
  t: Copy;
  language: Language;
  changes: number;
  fail: (error: unknown) => boolean;
  confirmIdentity: (force?: boolean, margin?: number) => Promise<string>;
};

/** What identifies and describes an update, in one line. */
export function UpdateFacts({
  update,
  language,
}: {
  update: Missing;
  language: Language;
}) {
  const c = patchCopy[language];
  const application = update.kind !== "windows";
  const facts = [
    application && c.kind[update.kind],
    application && update.package,
    update.installed && c.installedNow(update.installed),
    ...update.articles.map((number) => `KB${number}`),
    c.severity[update.severity] ?? update.severity,
    size(update.bytes, language),
    c.restart[update.restart],
  ].filter(Boolean);
  return (
    <>
      <small className="muted">{facts.join(" · ")}</small>
      {!unattended(update) && (
        <small className="muted">
          {update.terms ? c.terms : c.interactive}
        </small>
      )}
    </>
  );
}

/** Stands for all open packages where an update's key would. */
const PACKAGES = "packages";

/** The customer's missing updates and their approvals. */
export function Patches(props: Props) {
  const { tenant, t, language, changes, fail, confirmIdentity } = props;
  const c = patchCopy[language];
  const load = useCallback(() => api.patches(tenant), [tenant]);
  const live = useLive(load, changes, fail);
  const [approving, setApproving] = useState<string | null>(null);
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
      setApproving(null);
      setMessage({ error: false, text: done });
    } catch (error) {
      // Withdrawn or installed meanwhile; the fresh list shows it.
      const gone = error instanceof ApiError && error.status === 404;
      if (!gone && !fail(error))
        setMessage({ error: true, text: errorText(error, t) });
    } finally {
      await live.reload();
      setBusy(false);
    }
  };
  const withdraw = (approval: Approval) =>
    void change(c.withdrawn, (csrf) =>
      api.withdrawPatch(tenant, approval, csrf),
    );
  /** An empty scope stands for the whole customer. */
  const approve = (
    update: Missing,
    scope: string,
    restart: boolean,
    csrf: string,
  ) =>
    api.approvePatch(
      tenant,
      {
        ...update,
        level: scope ? "group" : "tenant",
        scope_id: scope || tenant,
      },
      restart,
      csrf,
    );
  const overview = live.value;
  const packages = openPackages(overview?.missing ?? []);
  const missing = new Set(overview?.missing.map(key));
  const past =
    overview?.approvals.filter((approval) => !missing.has(key(approval))) ?? [];
  const approvals = (list: Approval[]) => (
    <ul className="scripts-devices">
      {list.map((approval) => {
        const scope = approval.scope ? c.group(approval.scope) : c.everyone;
        return (
          <li key={`${key(approval)}-${approval.scope_id}`}>
            {scope}
            {approval.restart && ` (${c.withRestart})`} ·{" "}
            {c.approvedBy(
              approval.operator,
              moment(approval.approved_at, language) ?? "",
            )}{" "}
            <button
              type="button"
              className="button"
              disabled={busy}
              aria-label={`${c.withdraw}: ${approval.title}, ${scope}`}
              onClick={() => withdraw(approval)}
            >
              {c.withdraw}
            </button>
          </li>
        );
      })}
    </ul>
  );
  return (
    <section className="panel scripts-panel" aria-labelledby="patches-title">
      <div className="panel-heading">
        <div className="panel-title">
          <Icon name="refresh" />
          <h2 id="patches-title">{c.title}</h2>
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
      {!overview && !live.error && <p className="loading-line">{t.loading}</p>}
      {overview && (
        <p className="muted">
          {overview.devices === 0 ? c.noDevices : c.handled(overview.devices)}
        </p>
      )}
      {overview && overview.unavailable.length > 0 && (
        <div className="notice">
          <div>
            <ul className="plain-list">
              {overview.unavailable.map((source) => (
                <li key={`${source.kind}-${source.access}`}>
                  {c.source[source.kind]}: {c.onDevices(source.devices)}{" "}
                  {c.access[source.access] ?? source.access}
                </li>
              ))}
            </ul>
            {overview.unavailable.some((one) => one.kind !== "windows") && (
              <p>{c.route}</p>
            )}
          </div>
        </div>
      )}
      {overview && overview.devices > 0 && overview.missing.length === 0 && (
        <p className="muted">{c.none}</p>
      )}
      {packages.length > 1 && approving !== PACKAGES && (
        <div className="scripts-actions">
          <button
            type="button"
            className="button"
            disabled={busy}
            onClick={() => {
              setMessage(null);
              setApproving(PACKAGES);
            }}
          >
            {c.approvePackages(packages.length)}
          </button>
        </div>
      )}
      {overview && approving === PACKAGES && (
        <Approve
          title={c.approvePackages(packages.length)}
          hint={c.packagesHint}
          restarts={false}
          overview={overview}
          language={language}
          busy={busy}
          onCancel={() => setApproving(null)}
          onApprove={(scope) =>
            void change(c.approved, async (csrf) => {
              for (const update of packages)
                await approve(update, scope, false, csrf);
            })
          }
        />
      )}
      {overview && overview.missing.length > 0 && (
        <ul className="scripts-list">
          {overview.missing.map((update) => {
            const given = approvalsOf(update, overview.approvals);
            return (
              <li key={key(update)}>
                <div>
                  <strong>{update.title}</strong>
                  <small>{c.missingOn(update.devices)}</small>
                  <UpdateFacts update={update} language={language} />
                  {given.length > 0 && approvals(given)}
                </div>
                {unattended(update) && approving !== key(update) && (
                  <button
                    type="button"
                    className="button"
                    disabled={busy}
                    aria-label={`${c.approve}: ${update.title}`}
                    onClick={() => {
                      setMessage(null);
                      setApproving(key(update));
                    }}
                  >
                    {c.approve}
                  </button>
                )}
                {approving === key(update) && (
                  <Approve
                    title={update.title}
                    restarts={update.restart !== "never"}
                    overview={overview}
                    language={language}
                    busy={busy}
                    onCancel={() => setApproving(null)}
                    onApprove={(scope, restart) =>
                      void change(c.approved, (csrf) =>
                        approve(update, scope, restart, csrf),
                      )
                    }
                  />
                )}
              </li>
            );
          })}
        </ul>
      )}
      {past.length > 0 && (
        <>
          <h3>{c.past}</h3>
          <ul className="scripts-list">
            {past.map((approval) => (
              <li key={`${key(approval)}-${approval.scope_id}`}>
                <div>
                  <strong>{approval.title}</strong>
                  {approvals([approval])}
                </div>
              </li>
            ))}
          </ul>
        </>
      )}
    </section>
  );
}

function Approve({
  title,
  hint,
  restarts,
  overview,
  language,
  busy,
  onApprove,
  onCancel,
}: {
  title: string;
  hint?: string;
  /** Whether finishing it may need a restart the approval can allow. */
  restarts: boolean;
  overview: Overview;
  language: Language;
  busy: boolean;
  /** An empty scope stands for the whole customer. */
  onApprove: (scope: string, restart: boolean) => void;
  onCancel: () => void;
}) {
  const c = patchCopy[language];
  // A group comes first, so approving for everyone is a deliberate choice.
  const [scope, setScope] = useState(overview.groups[0]?.id ?? "");
  const [restart, setRestart] = useState(false);
  const submit = (event: FormEvent) => {
    event.preventDefault();
    onApprove(scope, restart);
  };
  return (
    <form className="scripts-editor maintenance-form" onSubmit={submit}>
      <fieldset disabled={busy}>
        <legend className="sr-only">{title}</legend>
        {hint && (
          <>
            <strong aria-hidden="true">{title}</strong>
            <p className="field-hint">{hint}</p>
          </>
        )}
        <label className="field">
          <span>{c.approveFor}</span>
          <select
            value={scope}
            onChange={(event) => setScope(event.target.value)}
          >
            {overview.groups.map((group) => (
              <option key={group.id} value={group.id}>
                {c.group(group.name)}
              </option>
            ))}
            <option value="">{c.everyone}</option>
          </select>
        </label>
        {restarts && (
          <>
            <label className="scripts-check">
              <input
                type="checkbox"
                checked={restart}
                onChange={(event) => setRestart(event.target.checked)}
              />
              {c.mayRestart}
            </label>
            <p className="field-hint">{c.serverHint}</p>
          </>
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
