import { type FormEvent, useCallback, useId, useState } from "react";
import { ApiError, api } from "../api";
import { useLive } from "../devices/useLive";
import { Icon } from "../Icon";
import type { Copy, Language } from "../i18n";
import { errorText } from "../SignIn";
import { ConfirmDialog } from "../tools/ConfirmDialog";
import { reportCopy } from "./copy";
import {
  daysOf,
  lastMonth,
  type ReportRequest,
  recipientsOf,
  type Schedule,
} from "./model";

type Message = { error: boolean; text: string };

const zone = () => Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";

function today() {
  const now = new Date();
  const two = (value: number) => String(value).padStart(2, "0");
  return `${now.getFullYear()}-${two(now.getMonth() + 1)}-${two(now.getDate())}`;
}

/** A report of the customer at once, and for those who manage them, by email. */
export function Reports({
  tenant,
  manage,
  csrf,
  t,
  language,
  changes,
  fail,
  confirmIdentity,
}: {
  tenant: string;
  manage: boolean;
  csrf: string;
  t: Copy;
  language: Language;
  changes: number;
  fail: (error: unknown) => boolean;
  confirmIdentity: (force?: boolean, margin?: number) => Promise<string>;
}) {
  const c = reportCopy[language];
  const id = useId();
  const [span, setSpan] = useState(() => lastMonth(today()));
  const [tongue, setTongue] = useState<Language>(language);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<Message | null>(null);
  const make = async (format: ReportRequest["format"]) => {
    const days = daysOf(span.from, span.until);
    if (days === null || span.from > today()) {
      setMessage({ error: true, text: c.range });
      return;
    }
    setBusy(true);
    setMessage(null);
    try {
      const file = await api.makeReport(
        tenant,
        { from: span.from, days, zone: zone(), language: tongue, format },
        csrf,
      );
      const address = URL.createObjectURL(file);
      const link = document.createElement("a");
      link.href = address;
      link.download = `midas-${span.from}-${days}.${format}`;
      link.click();
      setTimeout(() => URL.revokeObjectURL(address), 60_000);
      setMessage({ error: false, text: c.made });
    } catch (error) {
      if (error instanceof ApiError && error.status === 400)
        setMessage({ error: true, text: c.range });
      else if (!fail(error))
        setMessage({ error: true, text: errorText(error, t) });
    } finally {
      setBusy(false);
    }
  };
  const day = (name: "from" | "until") => (
    <label className="field">
      <span>{c[name]}</span>
      <input
        type="date"
        required
        max={today()}
        disabled={busy}
        value={span[name]}
        onChange={(event) => setSpan({ ...span, [name]: event.target.value })}
      />
    </label>
  );
  return (
    <section className="panel scripts-panel" aria-labelledby={`${id}-title`}>
      <div className="panel-heading">
        <div className="panel-title">
          <Icon name="list" />
          <h2 id={`${id}-title`}>{c.title}</h2>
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
      <form
        className="scripts-actions"
        onSubmit={(event) => {
          event.preventDefault();
          void make("pdf");
        }}
      >
        {day("from")}
        {day("until")}
        <Tongue
          label={c.language}
          names={c.languages}
          value={tongue}
          disabled={busy}
          onChange={setTongue}
        />
        <button type="submit" className="button primary" disabled={busy}>
          {c.pdf}
        </button>
        <button
          type="button"
          className="button"
          disabled={busy}
          onClick={() => void make("csv")}
        >
          {c.csv}
        </button>
      </form>
      {manage && (
        <Sending
          tenant={tenant}
          t={t}
          language={language}
          changes={changes}
          fail={fail}
          confirmIdentity={confirmIdentity}
        />
      )}
    </section>
  );
}

function Tongue({
  label,
  names,
  value,
  disabled,
  onChange,
}: {
  label: string;
  names: Record<Language, string>;
  value: Language;
  disabled: boolean;
  onChange: (value: Language) => void;
}) {
  return (
    <label className="field">
      <span>{label}</span>
      <select
        disabled={disabled}
        value={value}
        onChange={(event) =>
          onChange(event.target.value === "en" ? "en" : "hu")
        }
      >
        <option value="hu">{names.hu}</option>
        <option value="en">{names.en}</option>
      </select>
    </label>
  );
}

function Sending({
  tenant,
  t,
  language,
  changes,
  fail,
  confirmIdentity,
}: {
  tenant: string;
  t: Copy;
  language: Language;
  changes: number;
  fail: (error: unknown) => boolean;
  confirmIdentity: (force?: boolean, margin?: number) => Promise<string>;
}) {
  const c = reportCopy[language];
  const live = useLive(
    useCallback(() => api.reportSchedules(tenant), [tenant]),
    changes,
    fail,
  );
  const [every, setEvery] = useState<Schedule["every"]>("month");
  const [tongue, setTongue] = useState<Language>(language);
  const [people, setPeople] = useState("");
  const [asking, setAsking] = useState<Schedule | null>(null);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<Message | null>(null);
  const act = async (
    done: string,
    work: (csrf: string) => Promise<unknown>,
  ) => {
    setBusy(true);
    setMessage(null);
    try {
      await work(await confirmIdentity());
      setMessage({ error: false, text: done });
      return true;
    } catch (error) {
      if (!fail(error)) setMessage({ error: true, text: errorText(error, t) });
      return false;
    } finally {
      await live.reload();
      setBusy(false);
    }
  };
  const add = async (event: FormEvent) => {
    event.preventDefault();
    const recipients = recipientsOf(people);
    if (!recipients) {
      setMessage({ error: true, text: c.badRecipients });
      return;
    }
    const done = await act(c.added, (csrf) =>
      api.addReportSchedule(
        tenant,
        { every, zone: zone(), language: tongue, recipients },
        csrf,
      ),
    );
    if (done) setPeople("");
  };
  const moment = (one: Schedule) =>
    new Date(one.next_at * 1000).toLocaleString(
      language === "hu" ? "hu-HU" : "en-GB",
      { dateStyle: "medium", timeStyle: "short", timeZone: one.zone },
    );
  return (
    <>
      <h3>{c.schedules}</h3>
      <p className="muted">{c.schedulesHint}</p>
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
      {!live.value && !live.error && (
        <p className="loading-line">{t.loading}</p>
      )}
      {live.value?.schedules.length === 0 && <p className="muted">{c.none}</p>}
      {live.value && live.value.schedules.length > 0 && (
        <ul className="scripts-list">
          {live.value.schedules.map((one) => (
            <li key={one.id}>
              <div>
                <strong>{one.recipients.join(", ")}</strong>
                <small className="muted">
                  {[
                    c.every[one.every],
                    c.languages[one.language],
                    `${c.next(moment(one))} (${one.zone})`,
                  ].join(" · ")}
                </small>
              </div>
              <div className="scripts-actions">
                <button
                  type="button"
                  className="button danger"
                  disabled={busy}
                  aria-label={`${c.remove}: ${one.recipients.join(", ")}`}
                  onClick={() => setAsking(one)}
                >
                  {c.remove}
                </button>
              </div>
            </li>
          ))}
        </ul>
      )}
      <form className="scripts-actions" onSubmit={(event) => void add(event)}>
        <label className="field">
          <span>{c.everyLabel}</span>
          <select
            disabled={busy}
            value={every}
            onChange={(event) =>
              setEvery(event.target.value === "week" ? "week" : "month")
            }
          >
            <option value="month">{c.every.month}</option>
            <option value="week">{c.every.week}</option>
          </select>
        </label>
        <Tongue
          label={c.language}
          names={c.languages}
          value={tongue}
          disabled={busy}
          onChange={setTongue}
        />
        <label className="field">
          <span>{c.recipients}</span>
          <input
            required
            inputMode="email"
            autoComplete="off"
            spellCheck={false}
            maxLength={2600}
            disabled={busy}
            value={people}
            onChange={(event) => setPeople(event.target.value)}
          />
        </label>
        <button type="submit" className="button primary" disabled={busy}>
          {c.add}
        </button>
      </form>
      {live.value && live.value.deliveries.length > 0 && (
        <details>
          <summary>{c.recent}</summary>
          <ul className="scripts-list">
            {live.value.deliveries.map((one) => (
              <li key={`${one.period_from} ${one.recipient} ${one.created_at}`}>
                <div>
                  <strong>{one.recipient}</strong>
                  <small className="muted">
                    {c.period(one.period_from, one.days)} ·{" "}
                    {c.status[one.status]}
                  </small>
                </div>
              </li>
            ))}
          </ul>
        </details>
      )}
      {asking && (
        <ConfirmDialog
          question={c.ask(asking.recipients.join(", "))}
          cancel={c.cancel}
          onAnswer={(yes) => {
            setAsking(null);
            if (yes)
              void act(c.removed, (csrf) =>
                api.removeReportSchedule(tenant, asking.id, csrf),
              );
          }}
        />
      )}
    </>
  );
}
