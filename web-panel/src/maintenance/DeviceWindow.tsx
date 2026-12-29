import { useCallback } from "react";
import { api } from "../api";
import { moment } from "../devices/labels";
import { useLive } from "../devices/useLive";
import { Icon } from "../Icon";
import type { Copy, Language } from "../i18n";
import { errorText } from "../SignIn";
import { maintenanceCopy } from "./copy";

/** The window this device follows, and whether it is open. */
export function DeviceWindow({
  tenant,
  device,
  t,
  language,
  changes,
  fail,
}: {
  tenant: string;
  device: string;
  t: Copy;
  language: Language;
  changes: number;
  fail: (error: unknown) => boolean;
}) {
  const c = maintenanceCopy[language];
  const load = useCallback(
    () => api.deviceMaintenance(tenant, device),
    [tenant, device],
  );
  const live = useLive(load, changes, fail);
  const window = live.value?.window;
  return (
    <section
      className="panel scripts-panel"
      aria-labelledby="device-window-title"
    >
      <div className="panel-heading">
        <div className="panel-title">
          <Icon name="clock" />
          <h2 id="device-window-title">{c.device}</h2>
        </div>
      </div>
      {live.error ? (
        <p role="alert" className="form-error">
          {errorText(live.error, t)}
        </p>
      ) : null}
      {live.value && !window && (
        <p className={live.value.required ? "notice" : "muted"}>
          {live.value.required ? c.required : c.anytime}
        </p>
      )}
      {window && (
        <div>
          <p>
            <strong>
              {window.open
                ? c.openUntil(moment(window.closes_at, language) ?? "")
                : c.opensAt(moment(window.opens_at, language) ?? "")}
            </strong>
          </p>
          <p className="muted">{c.describe(window)}</p>
          <p className="muted">{c.from(c.level[window.level], window.name)}</p>
        </div>
      )}
    </section>
  );
}
