import { type FormEvent, useCallback, useState } from "react";
import { api } from "../api";
import { useLive } from "../devices/useLive";
import { editorFocus } from "../editorFocus";
import { Icon } from "../Icon";
import type { Copy, Language } from "../i18n";
import { errorText } from "../SignIn";
import { ConfirmDialog } from "../tools/ConfirmDialog";
import { notificationCopy } from "./copy";
import {
  accepted,
  addresses,
  type Channel,
  MOST_CHANNELS,
  type NewChannel,
} from "./model";

/** Where the customer's alerts are sent. */
export function Notifications({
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
  const c = notificationCopy[language];
  const load = useCallback(async () => {
    const [recipients, channels] = await Promise.all([
      api.alertRecipients(tenant),
      api.alertChannels(tenant),
    ]);
    return { emails: recipients.emails, channels };
  }, [tenant]);
  const live = useLive(load, changes, fail);
  const [busy, setBusy] = useState(false);
  const [adding, setAdding] = useState(false);
  const [removing, setRemoving] = useState<Channel | null>(null);
  const [message, setMessage] = useState<{
    error: boolean;
    text: string;
  } | null>(null);
  const act = async (
    work: (csrf: string) => Promise<{ error: boolean; text: string }>,
  ) => {
    setBusy(true);
    setMessage(null);
    try {
      setMessage(await work(await confirmIdentity()));
    } catch (error) {
      if (!fail(error)) setMessage({ error: true, text: errorText(error, t) });
    } finally {
      await live.reload();
      setBusy(false);
    }
  };
  const saveEmails = (text: string) => {
    const emails = addresses(text);
    if (!emails) {
      setMessage({ error: true, text: c.badEmails });
      return;
    }
    void act(async (csrf) => {
      await api.setAlertRecipients(tenant, emails, csrf);
      return { error: false, text: c.saved };
    });
  };
  const add = (channel: NewChannel) => {
    if (!accepted(channel.kind, channel.url)) {
      setMessage({ error: true, text: c.badUrl });
      return;
    }
    void act(async (csrf) => {
      await api.addAlertChannel(tenant, channel, csrf);
      setAdding(false);
      return { error: false, text: c.added };
    });
  };
  const reason = (code: string | null) => (code && c.reasons[code]) || code;
  const test = (channel: Channel) =>
    act(async (csrf) => {
      const result = await api.testAlertChannel(tenant, channel.id, csrf);
      return {
        error: !result.ok,
        text: result.ok
          ? c.tested(channel.label)
          : c.failed(channel.label, reason(result.error) ?? ""),
      };
    });
  const time = (at: number) =>
    new Date(at * 1000).toLocaleString(language === "hu" ? "hu-HU" : "en-GB");
  const state = (channel: Channel) => {
    if (channel.last_test_at === null) return c.untested;
    const at = time(channel.last_test_at);
    return channel.last_test_ok
      ? c.lastOk(at)
      : c.lastBad(at, reason(channel.last_error) ?? "");
  };
  return (
    <section
      className="panel scripts-panel"
      aria-labelledby="notifications-title"
    >
      <div className="panel-heading">
        <div className="panel-title">
          <Icon name="alert" />
          <h2 id="notifications-title">{c.title}</h2>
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
      {!live.value && !live.error && (
        <p className="loading-line">{t.loading}</p>
      )}
      {live.value && (
        <>
          <Emails
            key={live.value.emails.join()}
            emails={live.value.emails}
            c={c}
            busy={busy}
            onSave={saveEmails}
          />
          <h3>{c.channels}</h3>
          {live.value.channels.length === 0 && (
            <p className="muted">{c.noChannels}</p>
          )}
          <ul className="scripts-list">
            {live.value.channels.map((channel) => (
              <li key={channel.id}>
                <div>
                  <strong>{channel.label}</strong>
                  <small className="muted">
                    {channel.kind === "teams" ? "Teams" : "Slack"} ·{" "}
                    {channel.host} · {state(channel)}
                  </small>
                </div>
                <div className="scripts-actions">
                  <button
                    type="button"
                    className="button"
                    disabled={busy}
                    aria-label={`${c.test}: ${channel.label}`}
                    onClick={() => void test(channel)}
                  >
                    {c.test}
                  </button>
                  <button
                    type="button"
                    className="button danger"
                    disabled={busy}
                    aria-label={`${c.remove}: ${channel.label}`}
                    onClick={() => setRemoving(channel)}
                  >
                    {c.remove}
                  </button>
                </div>
              </li>
            ))}
          </ul>
          {adding ? (
            <ChannelForm
              c={c}
              busy={busy}
              onAdd={add}
              onCancel={() => setAdding(false)}
            />
          ) : (
            live.value.channels.length < MOST_CHANNELS && (
              <div>
                <button
                  type="button"
                  className="button"
                  disabled={busy}
                  onClick={() => setAdding(true)}
                >
                  {c.add}
                </button>
              </div>
            )
          )}
        </>
      )}
      {removing && (
        <ConfirmDialog
          question={c.askRemove(removing)}
          cancel={c.cancel}
          onAnswer={(yes) => {
            setRemoving(null);
            if (yes)
              void act(async (csrf) => {
                await api.removeAlertChannel(tenant, removing.id, csrf);
                return { error: false, text: c.removed };
              });
          }}
        />
      )}
    </section>
  );
}

type Texts = (typeof notificationCopy)[Language];

function Emails({
  emails,
  c,
  busy,
  onSave,
}: {
  emails: string[];
  c: Texts;
  busy: boolean;
  onSave: (text: string) => void;
}) {
  const [text, setText] = useState(emails.join("\n"));
  const submit = (event: FormEvent) => {
    event.preventDefault();
    onSave(text);
  };
  return (
    <form className="scripts-editor scripts-run" onSubmit={submit}>
      <label className="field">
        <span>{c.emails}</span>
        <textarea
          rows={3}
          spellCheck={false}
          autoComplete="off"
          aria-describedby="notification-emails-hint"
          disabled={busy}
          value={text}
          onChange={(event) => setText(event.target.value)}
        />
      </label>
      <p id="notification-emails-hint" className="field-hint">
        {c.emailsHint}
      </p>
      <div className="scripts-actions">
        <button
          type="submit"
          className="button"
          disabled={busy || text === emails.join("\n")}
        >
          {c.save}
        </button>
      </div>
    </form>
  );
}

function ChannelForm({
  c,
  busy,
  onAdd,
  onCancel,
}: {
  c: Texts;
  busy: boolean;
  onAdd: (channel: NewChannel) => void;
  onCancel: () => void;
}) {
  const [kind, setKind] = useState<Channel["kind"]>("teams");
  const [label, setLabel] = useState("");
  const [url, setUrl] = useState("");
  const submit = (event: FormEvent) => {
    event.preventDefault();
    onAdd({ kind, label: label.trim(), url: url.trim() });
  };
  return (
    <form
      ref={editorFocus}
      className="scripts-editor scripts-run"
      onSubmit={submit}
    >
      <fieldset disabled={busy}>
        <legend className="sr-only">{c.add}</legend>
        <div className="scripts-row">
          <label className="field">
            <span>{c.kind}</span>
            <select
              value={kind}
              onChange={(event) =>
                setKind(event.target.value === "slack" ? "slack" : "teams")
              }
            >
              <option value="teams">Teams</option>
              <option value="slack">Slack</option>
            </select>
          </label>
          <label className="field">
            <span>{c.label}</span>
            <input
              required
              maxLength={80}
              autoComplete="off"
              value={label}
              onChange={(event) => setLabel(event.target.value)}
            />
          </label>
        </div>
        <label className="field">
          <span>{c.url}</span>
          <input
            required
            type="password"
            maxLength={1024}
            autoComplete="off"
            aria-describedby="notification-url-hint"
            value={url}
            onChange={(event) => setUrl(event.target.value)}
          />
        </label>
        <p id="notification-url-hint" className="field-hint">
          {c.urlHint}
        </p>
        <div className="scripts-actions">
          <button type="submit" className="button">
            {c.add}
          </button>
          <button type="button" className="button secondary" onClick={onCancel}>
            {c.cancel}
          </button>
        </div>
      </fieldset>
    </form>
  );
}
