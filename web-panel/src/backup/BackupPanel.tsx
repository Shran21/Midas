import { useCallback } from "react";
import { api } from "../api";
import { bytes, moment } from "../devices/labels";
import { useLive } from "../devices/useLive";
import { Icon } from "../Icon";
import type { Copy, Language } from "../i18n";
import { errorText } from "../SignIn";
import { backupCopy } from "./copy";
import { type Backup, type Trouble, troubles } from "./model";

export function BackupPanel({
  t,
  language,
  changes,
  fail,
}: {
  t: Copy;
  language: Language;
  changes: number;
  fail: (error: unknown) => boolean;
}) {
  const c = backupCopy[language];
  const load = useCallback(() => api.backup(), []);
  const live = useLive(load, changes, fail);
  const backup = live.value?.backup;
  const text = (trouble: Trouble, about: Backup) => {
    if (trouble === "failed")
      return c.failed(
        moment(about.attempted_at, language) ?? "",
        about.error ?? "",
      );
    if (trouble === "overdue") return c.overdue;
    const reason = about.notes_error ?? "waiting";
    return c.notes(about.notes_owed, c.reasons[reason] ?? reason);
  };
  return (
    <section className="panel scripts-panel" aria-labelledby="backup-title">
      <div className="panel-heading">
        <div className="panel-title">
          <Icon name="server" />
          <h2 id="backup-title">{c.title}</h2>
        </div>
      </div>
      <p className="panel-description">{c.hint}</p>
      {live.error ? (
        <p role="alert" className="form-error">
          {errorText(live.error, t)}
        </p>
      ) : null}
      {backup === undefined && !live.error && (
        <p className="loading-line">{t.loading}</p>
      )}
      {backup === null && (
        <p role="alert" className="form-error">
          {c.none}
        </p>
      )}
      {backup && (
        <div className="audit-result">
          {troubles(backup).map((trouble) => (
            <p key={trouble} role="alert" className="form-error">
              {text(trouble, backup)}
            </p>
          ))}
          <p className="notice">
            {backup.succeeded_at === null
              ? c.first
              : c.last(
                  moment(backup.succeeded_at, language) ?? "",
                  bytes(backup.bytes ?? 0, language),
                )}
          </p>
        </div>
      )}
    </section>
  );
}
