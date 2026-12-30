import { type FormEvent, useCallback, useState } from "react";
import { ApiError, api, type DeviceSummary } from "../api";
import { moment } from "../devices/labels";
import { useLive } from "../devices/useLive";
import { editorFocus } from "../editorFocus";
import { Icon } from "../Icon";
import type { Copy, Language } from "../i18n";
import { errorText } from "../SignIn";
import {
  NOTICES,
  openRestart,
  type RestartView,
  WAITS,
  withdrawable,
} from "./restart";
import { restartCopy } from "./restartCopy";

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

/** How often the list is read again; a restart under way changes within seconds. */
const PERIOD = 10_000;

export function DeviceRestart(props: Props) {
  const { tenant, device, t, language, csrf, changes, fail } = props;
  const c = restartCopy[language];
  const load = useCallback(
    () => api.restarts(tenant, device.id),
    [tenant, device.id],
  );
  const live = useLive(load, changes, fail, PERIOD);
  const [withdrawing, setWithdrawing] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const withdraw = async (restart: RestartView) => {
    setWithdrawing(restart.id);
    setError(null);
    try {
      await api.cancelRestart(tenant, device.id, restart.id, csrf);
    } catch (failure) {
      setWithdrawing(null);
      // It may have ended meanwhile; the list shows how.
      const over = failure instanceof ApiError && failure.status === 409;
      if (!over && !fail(failure)) setError(errorText(failure, t));
    }
    await live.reload();
  };
  const pending = live.value?.some((item) => openRestart(item.status));
  return (
    <section className="panel scripts-panel" aria-labelledby="restart-title">
      <div className="panel-heading">
        <div className="panel-title">
          <Icon name="refresh" />
          <h2 id="restart-title">{c.title}</h2>
        </div>
      </div>
      {!device.capabilities.includes("restarts.run") ? (
        <p className="notice" role="status">
          {device.platform === "linux" ? c.linux : c.off}
        </p>
      ) : (
        <>
          <p className="muted">{c.offered}</p>
          {live.value && !pending && (
            <Request {...props} onRequested={() => void live.reload()} />
          )}
        </>
      )}
      {error && (
        <p role="alert" className="form-error">
          {error}
        </p>
      )}
      <h3>{c.recent}</h3>
      {live.error ? (
        <p role="alert" className="form-error">
          {errorText(live.error, t)}
        </p>
      ) : null}
      {!live.value && !live.error && (
        <p className="loading-line">{t.loading}</p>
      )}
      {live.value?.length === 0 && <p className="muted">{c.none}</p>}
      {live.value && live.value.length > 0 && (
        <ul className="scripts-list">
          {live.value.map((restart) => (
            <li key={restart.id}>
              <div>
                <strong
                  role={openRestart(restart.status) ? "status" : undefined}
                >
                  {c.status(restart)}
                </strong>
                <small className="muted">
                  {moment(restart.created_at, language)} · {restart.operator}
                  {restart.postponements > 0 &&
                    ` · ${c.postponed(restart.postponed, restart.postponements)}`}
                  {restart.status === "waiting" &&
                    restart.reason === "postponed" &&
                    ` · ${c.next(moment(restart.not_before, language) ?? "")}`}
                </small>
              </div>
              {withdrawable(restart.status) && (
                <button
                  type="button"
                  className="button"
                  disabled={withdrawing === restart.id}
                  onClick={() => void withdraw(restart)}
                >
                  {withdrawing === restart.id ? c.withdrawing : c.withdraw}
                </button>
              )}
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

function Request({
  tenant,
  device,
  t,
  language,
  fail,
  confirmIdentity,
  onRequested,
}: Props & { onRequested: () => void }) {
  const c = restartCopy[language];
  const [notice, setNotice] = useState(300);
  const [postponements, setPostponements] = useState(1);
  const [wait, setWait] = useState(86_400);
  const [outside, setOutside] = useState(false);
  const [typed, setTyped] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (typed !== device.name || busy) return;
    setBusy(true);
    setError(null);
    try {
      const csrf = await confirmIdentity();
      await api.requestRestart(
        tenant,
        device.id,
        {
          confirm: typed,
          warning_seconds: notice,
          postponements,
          outside_window: outside,
          wait_seconds: wait,
        },
        csrf,
      );
      onRequested();
    } catch (failure) {
      if (!fail(failure))
        setError(
          failure instanceof ApiError &&
            failure.code === "fresh_passkey_required"
            ? c.passkey
            : failure instanceof ApiError && failure.code === "conflict"
              ? c.exists
              : errorText(failure, t),
        );
    } finally {
      setBusy(false);
    }
  };
  return (
    <form
      ref={editorFocus}
      className="scripts-editor"
      onSubmit={(event) => void submit(event)}
    >
      <fieldset disabled={busy}>
        <legend className="sr-only">{c.request}</legend>
        <div className="scripts-row">
          <label className="field">
            <span>{c.notice}</span>
            <select
              value={notice}
              onChange={(event) => setNotice(Number(event.target.value))}
            >
              {NOTICES.map((seconds) => (
                <option key={seconds} value={seconds}>
                  {c.duration(seconds)}
                </option>
              ))}
            </select>
          </label>
          <label className="field">
            <span>{c.postponements}</span>
            <select
              value={postponements}
              onChange={(event) => setPostponements(Number(event.target.value))}
            >
              {[0, 1, 2, 3, 4, 5].map((count) => (
                <option key={count} value={count}>
                  {count === 0 ? c.noPostponement : c.times(count)}
                </option>
              ))}
            </select>
          </label>
          <label className="field">
            <span>{c.wait}</span>
            <select
              value={wait}
              onChange={(event) => setWait(Number(event.target.value))}
            >
              {WAITS.map((seconds) => (
                <option key={seconds} value={seconds}>
                  {c.duration(seconds)}
                </option>
              ))}
            </select>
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
        {outside && device.kind === "server" && (
          <p className="notice">{c.outsideHint}</p>
        )}
        <label className="field">
          <span>{c.confirm(device.name)}</span>
          <input
            autoComplete="off"
            value={typed}
            onChange={(event) => setTyped(event.target.value)}
          />
        </label>
        {error && (
          <p role="alert" className="form-error">
            {error}
          </p>
        )}
        <button
          type="submit"
          className="button primary"
          disabled={typed !== device.name}
        >
          {busy ? c.requesting : c.request}
        </button>
      </fieldset>
    </form>
  );
}
