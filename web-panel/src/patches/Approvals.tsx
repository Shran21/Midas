import { type FormEvent, useState } from "react";
import { moment } from "../devices/labels";
import { editorFocus } from "../editorFocus";
import type { Language } from "../i18n";
import { patchCopy } from "./copy";
import { type Approval, key, type Overview } from "./model";

/** Whom an update is approved for, and by whom. */
export function ApprovalList({
  approvals,
  language,
  busy,
  onWithdraw,
}: {
  approvals: Approval[];
  language: Language;
  busy: boolean;
  onWithdraw: (approval: Approval) => void;
}) {
  const c = patchCopy[language];
  return (
    <ul className="scripts-devices">
      {approvals.map((approval) => {
        const scope = approval.scope ? c.group(approval.scope) : c.everyone;
        return (
          <li key={`${key(approval)}-${approval.scope_id}`}>
            {scope}
            {approval.restart && ` (${c.withRestart})`} ·{" "}
            {c.approvedBy(
              approval.operator,
              moment(approval.approved_at, language) ?? "",
            )}{" "}
            <button
              type="button"
              className="button"
              disabled={busy}
              aria-label={`${c.withdraw}: ${approval.title}, ${scope}`}
              onClick={() => onWithdraw(approval)}
            >
              {c.withdraw}
            </button>
          </li>
        );
      })}
    </ul>
  );
}

export function ApprovalForm({
  title,
  hint,
  restarts,
  groups,
  language,
  busy,
  onApprove,
  onCancel,
}: {
  title: string;
  hint?: string;
  /** Whether finishing it may need a restart the approval can allow. */
  restarts: boolean;
  groups: Overview["groups"];
  language: Language;
  busy: boolean;
  /** An empty scope stands for the whole customer. */
  onApprove: (scope: string, restart: boolean) => void;
  onCancel: () => void;
}) {
  const c = patchCopy[language];
  // A group comes first, so approving for everyone is a deliberate choice.
  const [scope, setScope] = useState(groups[0]?.id ?? "");
  const [restart, setRestart] = useState(false);
  const submit = (event: FormEvent) => {
    event.preventDefault();
    onApprove(scope, restart);
  };
  return (
    <form
      ref={editorFocus}
      className="scripts-editor maintenance-form"
      onSubmit={submit}
    >
      <fieldset disabled={busy}>
        <legend className="sr-only">{title}</legend>
        {hint && (
          <>
            <strong aria-hidden="true">{title}</strong>
            <p className="field-hint">{hint}</p>
          </>
        )}
        <label className="field">
          <span>{c.approveFor}</span>
          <select
            value={scope}
            onChange={(event) => setScope(event.target.value)}
          >
            {groups.map((group) => (
              <option key={group.id} value={group.id}>
                {c.group(group.name)}
              </option>
            ))}
            <option value="">{c.everyone}</option>
          </select>
        </label>
        {restarts && (
          <>
            <label className="scripts-check">
              <input
                type="checkbox"
                checked={restart}
                onChange={(event) => setRestart(event.target.checked)}
              />
              {c.mayRestart}
            </label>
            <p className="field-hint">{c.serverHint}</p>
          </>
        )}
        <div className="scripts-actions">
          <button type="submit" className="button primary">
            {busy ? c.saving : c.save}
          </button>
          <button type="button" className="button" onClick={onCancel}>
            {c.cancel}
          </button>
        </div>
      </fieldset>
    </form>
  );
}
