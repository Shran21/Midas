import { type FormEvent, useState } from "react";
import { ApiError, api } from "../api";
import { Icon } from "../Icon";
import type { Copy, Language } from "../i18n";
import { errorText } from "../SignIn";
import { quickCopy } from "./copy";
import { codeOf, programAddress } from "./model";

/** Takes in somebody who has no agent, by the code their program shows. */
export function QuickSupport({
  tenant,
  csrf,
  t,
  language,
  fail,
  onOpen,
}: {
  tenant: string;
  csrf: string;
  t: Copy;
  language: Language;
  fail: (error: unknown) => boolean;
  onOpen: (device: string) => void;
}) {
  const c = quickCopy[language];
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{
    error: boolean;
    text: string;
  } | null>(null);
  const address = programAddress(window.location.origin);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(address);
      setMessage({ error: false, text: c.copied });
    } catch {
      setMessage({ error: true, text: c.notCopied });
    }
  };
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    const digits = codeOf(code);
    if (!digits) {
      setMessage({ error: true, text: c.bad });
      return;
    }
    setBusy(true);
    setMessage(null);
    try {
      const taken = await api.claimQuick(tenant, digits, csrf);
      onOpen(taken.device);
      return;
    } catch (error) {
      const status = error instanceof ApiError ? error.status : 0;
      if (status === 404) setMessage({ error: true, text: c.unknown });
      else if (status === 429) setMessage({ error: true, text: c.many });
      else if (!fail(error))
        setMessage({ error: true, text: errorText(error, t) });
    }
    setBusy(false);
  };
  return (
    <section className="panel scripts-panel" aria-labelledby="quick-title">
      <div className="panel-heading">
        <div className="panel-title">
          <Icon name="remote" />
          <h2 id="quick-title">{c.title}</h2>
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
      <div className="scripts-actions">
        <span>{c.link}</span>
        <code>{address}</code>
        <button type="button" className="button" onClick={() => void copy()}>
          {c.copy}
        </button>
      </div>
      <form
        className="scripts-actions"
        onSubmit={(event) => void submit(event)}
      >
        <label className="field">
          <span>{c.code}</span>
          <input
            required
            inputMode="numeric"
            autoComplete="off"
            maxLength={16}
            placeholder={c.placeholder}
            disabled={busy}
            value={code}
            onChange={(event) => setCode(event.target.value)}
          />
        </label>
        <button type="submit" className="button primary" disabled={busy}>
          {c.start}
        </button>
      </form>
    </section>
  );
}
