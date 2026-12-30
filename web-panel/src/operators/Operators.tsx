import { useCallback, useState } from "react";
import { api } from "../api";
import { useLive } from "../devices/useLive";
import { Icon } from "../Icon";
import type { Copy, Language } from "../i18n";
import { errorText } from "../SignIn";
import { ConfirmDialog } from "../tools/ConfirmDialog";
import { operatorCopy } from "./copy";
import {
  type Account,
  changed,
  type RecoveryCodes,
  type Step,
  steps,
} from "./model";

/** For the administrators of the platform: whose account works, and what it may do here. */
export function Operators({
  self,
  t,
  language,
  changes,
  fail,
  confirmIdentity,
}: {
  self: string;
  t: Copy;
  language: Language;
  changes: number;
  fail: (error: unknown) => boolean;
  confirmIdentity: (force?: boolean, margin?: number) => Promise<string>;
}) {
  const c = operatorCopy[language];
  const live = useLive(
    useCallback(() => api.operators(), []),
    changes,
    fail,
  );
  const [asking, setAsking] = useState<{ account: Account; step: Step } | null>(
    null,
  );
  const [forget, setForget] = useState<string | null>(null);
  const [codes, setCodes] = useState<RecoveryCodes | null>(null);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{
    error: boolean;
    text: string;
  } | null>(null);
  const act = async ({ account, step }: { account: Account; step: Step }) => {
    setBusy(true);
    setMessage(null);
    setCodes(null);
    try {
      const csrf = await confirmIdentity();
      if (step === "recover")
        setCodes(
          await api.recoverOperator(account.id, forget === account.id, csrf),
        );
      else await api.changeOperator(account.id, changed(account, step), csrf);
      setMessage({ error: false, text: c.done[step] });
      setForget(null);
    } catch (error) {
      if (!fail(error)) setMessage({ error: true, text: errorText(error, t) });
    } finally {
      await live.reload();
      setBusy(false);
    }
  };
  return (
    <section className="panel scripts-panel" aria-labelledby="operators-title">
      <div className="panel-heading">
        <div className="panel-title">
          <Icon name="key" />
          <h2 id="operators-title">{c.title}</h2>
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
      {codes && (
        <section className="codes-panel" aria-live="polite">
          <h3>
            {codes.display_name} · {codes.login}
          </h3>
          <p>{c.codes}</p>
          <ol className="code-list">
            {codes.recovery_codes.map((code) => (
              <li key={code}>
                <code>{code}</code>
              </li>
            ))}
          </ol>
          <button
            type="button"
            className="button secondary"
            onClick={() => setCodes(null)}
          >
            {t.hideCodes}
          </button>
        </section>
      )}
      {live.error ? (
        <p role="alert" className="form-error">
          {errorText(live.error, t)}
        </p>
      ) : null}
      {!live.value && !live.error && (
        <p className="loading-line">{t.loading}</p>
      )}
      <ul className="scripts-list">
        {live.value?.map((account) => {
          const can = steps(account, self);
          const facts = [
            account.login,
            !account.enabled && c.disabled,
            account.platform_admin && c.admin,
            account.directory ? c.directory : c.passkeys(account.passkeys),
            account.id === self && c.self,
          ];
          return (
            <li key={account.id}>
              <div>
                <strong>{account.display_name}</strong>
                <small className="muted">
                  {facts.filter(Boolean).join(" · ")}
                </small>
              </div>
              {can.length > 0 && (
                <div className="scripts-actions">
                  {can.includes("recover") && (
                    <label className="scripts-check" title={c.forgetHint}>
                      <input
                        type="checkbox"
                        checked={forget === account.id}
                        disabled={busy}
                        aria-label={`${c.forget}: ${account.display_name}. ${c.forgetHint}`}
                        onChange={(event) =>
                          setForget(event.target.checked ? account.id : null)
                        }
                      />
                      <span>{c.forget}</span>
                    </label>
                  )}
                  {can.map((step) => (
                    <button
                      key={step}
                      type="button"
                      className={
                        step === "disable" ? "button danger" : "button"
                      }
                      disabled={busy}
                      aria-label={`${c.steps[step]}: ${account.display_name}`}
                      onClick={() => setAsking({ account, step })}
                    >
                      {c.steps[step]}
                    </button>
                  ))}
                </div>
              )}
            </li>
          );
        })}
      </ul>
      {asking && (
        <ConfirmDialog
          question={c.ask(asking.step, asking.account)}
          cancel={c.cancel}
          onAnswer={(yes) => {
            setAsking(null);
            if (yes) void act(asking);
          }}
        />
      )}
    </section>
  );
}
