import { type FormEvent, useCallback, useState } from "react";
import { api } from "../api";
import { moment } from "../devices/labels";
import { useLive } from "../devices/useLive";
import { Icon } from "../Icon";
import type { Copy, Language } from "../i18n";
import { errorText } from "../SignIn";
import { ConfirmDialog } from "../tools/ConfirmDialog";
import { haltCopy } from "./copy";
import { type Ended, endedList, type Stop, validReason } from "./model";

type Common = {
  /** Without a customer it is the stop for all of them. */
  tenant: string | null;
  tenantName: string;
  t: Copy;
  language: Language;
  changes: number;
  fail: (error: unknown) => boolean;
};

function useStops({ tenant, changes, fail }: Common) {
  const load = useCallback(() => api.emergencyStops(tenant), [tenant]);
  return useLive(load, changes, fail);
}

function Facts({
  stop,
  scope,
  language,
}: {
  stop: Stop;
  scope: string;
  language: Language;
}) {
  const c = haltCopy[language];
  return (
    <>
      <strong>{c.active(scope)}</strong>{" "}
      <span>
        {c.reason}: {stop.reason} ·{" "}
        {c.since(
          stop.started_by ?? c.unknown,
          moment(stop.started_at, language) ?? "",
        )}
      </span>
    </>
  );
}

/** On every page of the customer, because it explains why nothing starts. */
export function StopBanner(props: Common) {
  const { language, tenantName } = props;
  const c = haltCopy[language];
  const stops = useStops(props).value;
  if (!stops || (!stops.tenant && !stops.platform)) return null;
  return (
    <div className="stop-banner" role="alert">
      <Icon name="alert" />
      <div>
        {stops.platform && (
          <p>
            <Facts
              stop={stops.platform}
              scope={c.everyone}
              language={language}
            />
          </p>
        )}
        {stops.tenant && (
          <p>
            <Facts stop={stops.tenant} scope={tenantName} language={language} />
          </p>
        )}
        <p>{c.stays}</p>
      </div>
    </div>
  );
}

export function StopPanel(
  props: Common & {
    csrf: string;
    confirmIdentity: (force?: boolean, margin?: number) => Promise<string>;
    onChanged: () => void;
  },
) {
  const { tenant, tenantName, t, language, csrf, fail } = props;
  const c = haltCopy[language];
  const live = useStops(props);
  const [reason, setReason] = useState("");
  const [asking, setAsking] = useState(false);
  const [busy, setBusy] = useState(false);
  const [ended, setEnded] = useState<Ended | null>(null);
  const [error, setError] = useState<unknown>(null);
  const scope = tenant ? tenantName : c.everyone;
  const stop = tenant ? live.value?.tenant : live.value?.platform;
  const act = async (work: () => Promise<Ended | null>) => {
    setBusy(true);
    setError(null);
    try {
      setEnded(await work());
      setReason("");
      await live.reload();
      props.onChanged();
    } catch (problem) {
      if (!fail(problem)) setError(problem);
    } finally {
      setBusy(false);
    }
  };
  const answered = (yes: boolean) => {
    setAsking(false);
    if (!yes) return;
    if (stop)
      void act(async () => {
        await api.liftStop(tenant, await props.confirmIdentity());
        return null;
      });
    // Stopping must not wait for a passkey.
    else void act(() => api.startStop(tenant, reason.trim(), csrf));
  };
  return (
    <section
      className="panel scripts-panel stop-panel"
      aria-labelledby="stop-title"
    >
      <div className="panel-heading">
        <div className="panel-title">
          <Icon name="alert" />
          <h2 id="stop-title">{c.title}</h2>
        </div>
        {stop && (
          <button
            type="button"
            className="button secondary"
            disabled={busy}
            onClick={() => setAsking(true)}
          >
            {c.lift}
          </button>
        )}
      </div>
      <p className="panel-description">
        {tenant ? c.tenantHint : c.platformHint}
      </p>
      {live.error || error ? (
        <p role="alert" className="form-error">
          {errorText(error ?? live.error, t)}
        </p>
      ) : null}
      {ended && (
        <p role="status" className="notice">
          {endedList(ended, c.counts)
            ? c.ended(endedList(ended, c.counts))
            : c.nothing}
        </p>
      )}
      {stop && (
        <p className="form-error">
          <Facts stop={stop} scope={scope} language={language} />
        </p>
      )}
      {tenant && live.value?.platform && !stop && (
        <p className="muted">{c.otherScope}</p>
      )}
      {live.value && !stop && (
        <form
          className="inline-form"
          onSubmit={(event: FormEvent) => {
            event.preventDefault();
            if (validReason(reason)) setAsking(true);
          }}
        >
          <label className="field">
            <span>{c.reason}</span>
            <input
              value={reason}
              maxLength={500}
              required
              onChange={(event) => setReason(event.target.value)}
              aria-describedby="stop-reason-hint"
            />
            <small id="stop-reason-hint">{c.reasonHint}</small>
          </label>
          <button
            type="submit"
            className="button danger"
            disabled={busy || !validReason(reason)}
          >
            {c.start}
          </button>
        </form>
      )}
      {asking && (
        <ConfirmDialog
          question={stop ? c.liftQuestion(scope) : c.startQuestion(scope)}
          cancel={c.cancel}
          onAnswer={answered}
        />
      )}
    </section>
  );
}
