import { useCallback, useEffect, useId, useState } from "react";
import { ApiError, api } from "../api";
import { useLive } from "../devices/useLive";
import { Icon } from "../Icon";
import type { Copy, Language } from "../i18n";
import { errorText } from "../SignIn";
import { pushCopy } from "./copy";
import {
  ability,
  browserName,
  digestOf,
  fromBase64Url,
  type Subscription,
} from "./model";

const supported = () =>
  "serviceWorker" in navigator &&
  "PushManager" in window &&
  "Notification" in window;

function now() {
  return ability({
    push: supported(),
    permission: "Notification" in window ? Notification.permission : null,
    agent: navigator.userAgent,
    touch: navigator.maxTouchPoints,
    installed: window.matchMedia("(display-mode: standalone)").matches,
  });
}

/** Alerts on this phone or browser, which its owner turns on and off. */
export function Push({
  csrf,
  t,
  language,
  fail,
}: {
  csrf: string;
  t: Copy;
  language: Language;
  fail: (error: unknown) => boolean;
}) {
  const c = pushCopy[language];
  const id = useId();
  const live = useLive(
    useCallback(() => api.pushSubscriptions(), []),
    0,
    fail,
  );
  const [can, setCan] = useState(now);
  const [digest, setDigest] = useState<string | null>(null);
  const [severity, setSeverity] =
    useState<Subscription["severity"]>("critical");
  const [details, setDetails] = useState(false);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{
    error: boolean;
    text: string;
  } | null>(null);
  useEffect(() => {
    if (!supported()) return;
    let active = true;
    // Without a service worker, as in development, this simply never answers.
    void navigator.serviceWorker.ready
      .then((worker) => worker.pushManager.getSubscription())
      .then((own) => (own ? digestOf(own.endpoint) : null))
      .then((own) => active && setDigest(own))
      .catch(() => undefined);
    return () => {
      active = false;
    };
  }, []);
  const mine = live.value?.subscriptions.find((one) => one.digest === digest);
  useEffect(() => {
    if (!mine) return;
    setSeverity(mine.severity);
    setDetails(mine.details);
  }, [mine]);
  const act = async (work: () => Promise<{ error: boolean; text: string }>) => {
    setBusy(true);
    setMessage(null);
    try {
      setMessage(await work());
    } catch (error) {
      if (error instanceof ApiError && error.status === 409)
        setMessage({ error: true, text: c.many });
      else if (!(error instanceof ApiError))
        setMessage({ error: true, text: c.failed });
      else if (!fail(error))
        setMessage({ error: true, text: errorText(error, t) });
    } finally {
      await live.reload();
      setCan(now());
      setBusy(false);
    }
  };
  const turnOn = (key: string) =>
    act(async () => {
      if ((await Notification.requestPermission()) !== "granted")
        return { error: true, text: c.refused };
      const worker = await navigator.serviceWorker.ready;
      const wanted = fromBase64Url(key);
      let own = await worker.pushManager.getSubscription();
      const known = own?.options.applicationServerKey;
      // One made for another server, or before it was set up anew, is of no use.
      if (own && known && !sameBytes(new Uint8Array(known), wanted)) {
        await own.unsubscribe();
        own = null;
      }
      own ??= await worker.pushManager.subscribe({
        userVisibleOnly: true,
        applicationServerKey: wanted,
      });
      const { keys } = own.toJSON();
      await api.pushSubscribe(
        {
          endpoint: own.endpoint,
          p256dh: keys?.p256dh ?? "",
          auth: keys?.auth ?? "",
          label: browserName(navigator.userAgent),
          language,
          severity,
          details,
        },
        csrf,
      );
      setDigest(await digestOf(own.endpoint));
      return { error: false, text: c.enabled };
    });
  const turnOff = (one: Subscription) =>
    act(async () => {
      await api.pushUnsubscribe(one.id, csrf);
      if (one.digest === digest) {
        const worker = await navigator.serviceWorker.ready;
        await (await worker.pushManager.getSubscription())?.unsubscribe();
        setDigest(null);
      }
      return { error: false, text: c.removed };
    });
  const test = (one: Subscription) =>
    act(async () => {
      const result = await api.pushTest(one.id, csrf);
      return result.ok
        ? { error: false, text: c.tested }
        : { error: true, text: c.testFailed };
    });
  return (
    <section className="panel scripts-panel" aria-labelledby={`${id}-title`}>
      <div className="panel-heading">
        <div className="panel-title">
          <Icon name="alert" />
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
      {live.error ? (
        <p role="alert" className="form-error">
          {errorText(live.error, t)}
        </p>
      ) : null}
      {!live.value && !live.error && (
        <p className="loading-line">{t.loading}</p>
      )}
      {can !== "ready" && <p className="notice">{c.abilities[can]}</p>}
      {can === "ready" && live.value && (
        <form
          className="scripts-editor"
          onSubmit={(event) => {
            event.preventDefault();
            if (live.value) void turnOn(live.value.key);
          }}
        >
          <label className="field">
            <span>{c.severity}</span>
            <select
              disabled={busy}
              value={severity}
              onChange={(event) =>
                setSeverity(
                  event.target.value === "warning" ? "warning" : "critical",
                )
              }
            >
              <option value="critical">{c.severities.critical}</option>
              <option value="warning">{c.severities.warning}</option>
            </select>
          </label>
          <label className="scripts-check">
            <input
              type="checkbox"
              checked={details}
              disabled={busy}
              aria-describedby={`${id}-details`}
              onChange={(event) => setDetails(event.target.checked)}
            />
            <span>{c.details}</span>
          </label>
          <p id={`${id}-details`} className="muted">
            {c.detailsHint}
          </p>
          <div className="scripts-actions">
            <button type="submit" className="button primary" disabled={busy}>
              {mine ? c.change : c.on}
            </button>
          </div>
        </form>
      )}
      {live.value && live.value.subscriptions.length > 0 && (
        <>
          <h3>{c.list}</h3>
          <ul className="scripts-list">
            {live.value.subscriptions.map((one) => (
              <li key={one.id}>
                <div>
                  <strong>{one.label}</strong>
                  <small className="muted">
                    {[
                      one === mine && c.own,
                      c.severities[one.severity],
                      one.details && c.withDetails,
                      one.last_error && c.trouble,
                    ]
                      .filter(Boolean)
                      .join(" · ")}
                  </small>
                </div>
                <div className="scripts-actions">
                  <button
                    type="button"
                    className="button"
                    disabled={busy}
                    aria-label={`${c.test}: ${one.label}`}
                    onClick={() => void test(one)}
                  >
                    {c.test}
                  </button>
                  <button
                    type="button"
                    className="button danger"
                    disabled={busy}
                    aria-label={`${c.remove}: ${one.label}`}
                    onClick={() => void turnOff(one)}
                  >
                    {c.remove}
                  </button>
                </div>
              </li>
            ))}
          </ul>
        </>
      )}
    </section>
  );
}

function sameBytes(one: Uint8Array, other: Uint8Array) {
  return (
    one.length === other.length && one.every((byte, at) => byte === other[at])
  );
}
