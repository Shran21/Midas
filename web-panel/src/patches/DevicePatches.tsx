import { useCallback, useState } from "react";
import { api, type DeviceSummary } from "../api";
import { moment } from "../devices/labels";
import { useLive } from "../devices/useLive";
import { Icon } from "../Icon";
import type { Copy, Language } from "../i18n";
import { errorText } from "../SignIn";
import { patchCopy } from "./copy";
import { ending, hex, key, type PatchRun } from "./model";
import { UpdateFacts } from "./Patches";

/** What this device misses, and what was installed on it from here. */
export function DevicePatches({
  tenant,
  device,
  t,
  language,
  csrf,
  changes,
  fail,
}: {
  tenant: string;
  device: DeviceSummary;
  t: Copy;
  language: Language;
  csrf: string;
  changes: number;
  fail: (error: unknown) => boolean;
}) {
  const c = patchCopy[language];
  const load = useCallback(
    () => api.devicePatches(tenant, device.id),
    [tenant, device.id],
  );
  const live = useLive(load, changes, fail, 30_000);
  const [searching, setSearching] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const search = async () => {
    setError(null);
    try {
      await api.refresh(tenant, device.id, csrf);
      setSearching(true);
    } catch (failure) {
      if (!fail(failure)) setError(errorText(failure, t));
    }
  };
  const offered = device.capabilities.includes("patches.install");
  const view = live.value;
  return (
    <section
      className="panel scripts-panel"
      aria-labelledby="device-patches-title"
    >
      <div className="panel-heading">
        <div className="panel-title">
          <Icon name="refresh" />
          <h2 id="device-patches-title">{c.device}</h2>
        </div>
        {offered && (
          <button
            type="button"
            className="button"
            disabled={!device.online || searching}
            onClick={() => void search()}
          >
            {c.search}
          </button>
        )}
      </div>
      {!offered && (
        <p className="notice" role="status">
          {c.off}
        </p>
      )}
      {searching && (
        <p className="notice" role="status">
          {c.searching}
        </p>
      )}
      {error && (
        <p role="alert" className="form-error">
          {error}
        </p>
      )}
      {live.error ? (
        <p role="alert" className="form-error">
          {errorText(live.error, t)}
        </p>
      ) : null}
      {!view && !live.error && <p className="loading-line">{t.loading}</p>}
      {view && offered && view.sources.length === 0 && (
        <p className="muted">{c.notSearched}</p>
      )}
      {view && view.sources.length > 0 && (
        <ul className="plain-list">
          {view.sources.map((source) => (
            <li key={source.kind}>
              <strong>{c.source[source.kind]}</strong>:{" "}
              {[
                source.access !== "available" &&
                  (c.access[source.access] ?? source.access),
                source.access === "failed" &&
                  source.code !== 0 &&
                  hex(source.code),
                source.searched_at !== null &&
                  c.searched(moment(source.searched_at, language) ?? ""),
                source.access !== "available" &&
                  source.searched_at !== null &&
                  c.stale,
              ]
                .filter(Boolean)
                .join(", ")}
            </li>
          ))}
        </ul>
      )}
      {view?.sources.some((source) => source.searched_at !== null) && (
        <>
          <h3>{c.missing}</h3>
          {view.missing.length === 0 ? (
            <p className="muted">{c.current}</p>
          ) : (
            <ul className="scripts-list">
              {view.missing.map((update) => (
                <li key={key(update)}>
                  <div>
                    <strong>{update.title}</strong>
                    <UpdateFacts update={update} language={language} />
                  </div>
                  {update.approved && (
                    <span className="count-badge">{c.isApproved}</span>
                  )}
                </li>
              ))}
            </ul>
          )}
        </>
      )}
      {view && (offered || view.runs.length > 0) && (
        <>
          <h3>{c.runs}</h3>
          {view.runs.length === 0 ? (
            <p className="muted">{c.noRuns}</p>
          ) : (
            <ul className="scripts-list">
              {view.runs.map((run) => (
                <Installation key={run.id} run={run} language={language} />
              ))}
            </ul>
          )}
        </>
      )}
    </section>
  );
}

function Installation({
  run,
  language,
}: {
  run: PatchRun;
  language: Language;
}) {
  const c = patchCopy[language];
  return (
    <li>
      <div>
        <strong>{c.status(run)}</strong>
        <small className="muted">
          {moment(run.created_at, language)}
          {run.error !== null && ` · ${hex(run.error)}`}
        </small>
        {run.items.length > 0 && (
          <ul className="scripts-devices">
            {run.items.map((item) => {
              const result = run.results.find(
                (one) => one.id === item.id && one.revision === item.revision,
              );
              const code =
                result && ending(item.kind, result.outcome, result.code);
              return (
                <li key={`${item.id}.${item.revision}`}>
                  {item.title}
                  {result && `: ${c.outcome[result.outcome] ?? result.outcome}`}
                  {code &&
                    ` (${item.kind === "package" ? c.exitCode(code) : code})`}
                </li>
              );
            })}
          </ul>
        )}
      </div>
    </li>
  );
}
