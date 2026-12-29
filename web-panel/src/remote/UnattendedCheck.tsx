import { type FormEvent, useEffect, useId, useRef, useState } from "react";
import {
  ApiError,
  api,
  type DeviceSummary,
  type SessionSelection,
} from "../api";
import type { Language } from "../i18n";
import { endsAt, type Started } from "./AttendedRequest";
import { decisionCopy } from "./decisionCopy";
import { readDecision, readRequest, validReason } from "./model";

type Props = {
  tenant: string;
  device: DeviceSummary;
  session: SessionSelection;
  csrf: string;
  language: Language;
  fail: (error: unknown) => boolean;
  confirmIdentity: (force?: boolean, margin?: number) => Promise<string>;
  /** Another request or connection from this page is still running. */
  blocked: boolean;
  onStarted: (started: Started) => void;
};

/** Seconds a passkey confirmation must stay fresh for the session to start. */
const START_MARGIN = 30;
type Feedback = {
  kind:
    | "eligible"
    | "consent"
    | "expired"
    | "denied"
    | "unavailable"
    | "failed"
    | "busy"
    | "fresh"
    | "invalidReason";
  deadline?: number;
};

function problem(error: unknown): Feedback["kind"] {
  if (!(error instanceof ApiError)) return "failed";
  if (error.code === "fresh_passkey_required") return "fresh";
  if (error.code === "local_consent_required") return "consent";
  if (error.code === "conflict") return "busy";
  if (error.status === 409) return "unavailable";
  return [403, 404].includes(error.status) ? "denied" : "failed";
}

export function UnattendedCheck({
  tenant,
  device,
  session,
  csrf,
  language,
  fail,
  confirmIdentity,
  blocked,
  onStarted,
}: Props) {
  const c = decisionCopy[language];
  const id = useId();
  const [mode, setMode] = useState<"normal" | "administrative">("normal");
  const [reason, setReason] = useState("");
  const [busy, setBusy] = useState<"check" | "start" | null>(null);
  const [feedback, setFeedback] = useState<Feedback | null>(null);
  const request = useRef<AbortController | null>(null);
  const mounted = useRef(false);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      request.current?.abort();
      request.current = null;
      if (timer.current !== null) clearTimeout(timer.current);
    };
  }, []);
  useEffect(() => {
    if (feedback?.deadline === undefined) return;
    const timeout = setTimeout(
      () => setFeedback({ kind: "expired" }),
      Math.max(0, feedback.deadline - performance.now()),
    );
    return () => clearTimeout(timeout);
  }, [feedback]);

  /** One request at a time, given up after `limit`; a changed target drops its answer. */
  const run = async (
    kind: "check" | "start",
    limit: number,
    work: (signal: AbortSignal, current: () => boolean) => Promise<void>,
  ) => {
    if (request.current || busy || document.visibilityState !== "visible")
      return;
    if (!validReason(reason)) {
      setFeedback({ kind: "invalidReason" });
      return;
    }
    const controller = new AbortController();
    request.current = controller;
    const current = () => request.current === controller;
    setBusy(kind);
    setFeedback(null);
    const timeout = setTimeout(() => {
      if (!current()) return;
      request.current = null;
      controller.abort();
      setBusy(null);
      setFeedback({ kind: "unavailable" });
    }, limit);
    timer.current = timeout;
    try {
      await work(controller.signal, current);
    } catch (error) {
      if (current() && !fail(error)) setFeedback({ kind: problem(error) });
    } finally {
      clearTimeout(timeout);
      if (current()) {
        request.current = null;
        setBusy(null);
      }
    }
  };

  const check = (event: FormEvent) => {
    event.preventDefault();
    void run("check", 12_000, async (signal, current) => {
      const result = await api.checkUnattended(
        tenant,
        device.id,
        { mode, uac: true, reason, session },
        csrf,
        signal,
      );
      if (!current()) return;
      const received = performance.now();
      const wallNow = Date.now();
      const decision = readDecision(result, session, wallNow);
      if (!decision) throw new Error("invalid decision");
      setFeedback(
        decision.kind === "eligible"
          ? {
              kind: "eligible",
              deadline: received + Math.max(0, decision.expires - wallNow),
            }
          : { kind: "consent" },
      );
    });
  };

  // The passkey prompt has no time limit of ours, so only the request itself is timed.
  const start = async () => {
    if (busy || blocked) return;
    if (!validReason(reason)) {
      setFeedback({ kind: "invalidReason" });
      return;
    }
    let token: string;
    try {
      token = await confirmIdentity(false, START_MARGIN);
    } catch (error) {
      if (mounted.current && !fail(error)) setFeedback({ kind: "fresh" });
      return;
    }
    if (!mounted.current) return;
    await run("start", 25_000, async (signal, current) => {
      const response = await api.startUnattended(
        tenant,
        device.id,
        { mode, uac: true, reason, session },
        token,
        signal,
      );
      const received = performance.now();
      const value = readRequest(response);
      if (
        !value?.unattended ||
        value.os_session_id !== session.os_session_id ||
        value.mode !== mode
      )
        throw new Error("invalid request");
      if (current())
        onStarted({
          request: value,
          account: "",
          ends: endsAt(value, received),
        });
    });
  };
  const authenticate = async () => {
    if (busy) return;
    setBusy("check");
    try {
      await confirmIdentity(true);
    } catch (error) {
      if (mounted.current && !fail(error)) setFeedback({ kind: "fresh" });
    } finally {
      if (mounted.current) setBusy(null);
    }
  };
  const status =
    feedback?.kind === "eligible" &&
    performance.now() >= (feedback.deadline ?? 0)
      ? "expired"
      : feedback?.kind;
  if (!device.permissions.includes("remote.uac.interact"))
    return (
      <p className="notice" role="status">
        {c.needsUac}
      </p>
    );
  return (
    <form
      className="remote-check"
      onSubmit={check}
      aria-labelledby={`${id}-title`}
    >
      <h3 id={`${id}-title`}>{c.title}</h3>
      <p className="muted">{c.intro}</p>
      <fieldset disabled={busy !== null}>
        <label htmlFor={`${id}-mode`}>{c.mode}</label>
        <select
          id={`${id}-mode`}
          value={mode}
          onChange={(event) => {
            setMode(
              event.target.value === "administrative"
                ? "administrative"
                : "normal",
            );
            setFeedback(null);
          }}
        >
          <option value="normal">{c.normal}</option>
          {device.permissions.includes("remote.admin") && (
            <option value="administrative">{c.admin}</option>
          )}
        </select>
        <p className="muted">{c.uac}</p>
        <label htmlFor={`${id}-reason`}>{c.reason}</label>
        <input
          id={`${id}-reason`}
          value={reason}
          required
          maxLength={512}
          aria-describedby={`${id}-hint`}
          onChange={(event) => {
            setReason(event.target.value);
            setFeedback(null);
          }}
        />
        <p id={`${id}-hint`} className="muted">
          {c.reasonHint}
        </p>
        <div className="remote-request-actions">
          <button
            type="button"
            className="button primary"
            disabled={blocked}
            onClick={() => void start()}
          >
            {busy === "start" ? c.starting : c.start}
          </button>
          <button type="submit" className="button">
            {busy === "check" ? c.checking : c.check}
          </button>
        </div>
      </fieldset>
      {status && (
        <p
          role={
            status === "eligible" ||
            status === "consent" ||
            status === "expired"
              ? "status"
              : "alert"
          }
          className="notice"
        >
          {c[status]}
        </p>
      )}
      {status === "fresh" && (
        <button
          type="button"
          className="button"
          disabled={busy !== null}
          onClick={() => void authenticate()}
        >
          {c.authenticate}
        </button>
      )}
    </form>
  );
}
