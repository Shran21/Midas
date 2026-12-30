import { useCallback, useState } from "react";
import { ApiError, api } from "../api";
import { useLive } from "../devices/useLive";
import { Icon } from "../Icon";
import type { Copy, Language } from "../i18n";
import { errorText } from "../SignIn";
import { ApprovalForm, ApprovalList } from "./Approvals";
import { patchCopy } from "./copy";
import {
  type Approval,
  approvalsOf,
  key,
  type Missing,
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
    <ApprovalList
      approvals={list}
      language={language}
      busy={busy}
      onWithdraw={withdraw}
    />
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
        <ApprovalForm
          title={c.approvePackages(packages.length)}
          hint={c.packagesHint}
          restarts={false}
          groups={overview.groups}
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
                  <ApprovalForm
                    title={update.title}
                    restarts={update.restart !== "never"}
                    groups={overview.groups}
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
