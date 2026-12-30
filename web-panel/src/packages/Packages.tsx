import { type FormEvent, useCallback, useState } from "react";
import { ApiError, api } from "../api";
import { useLive } from "../devices/useLive";
import { editorFocus } from "../editorFocus";
import { Icon } from "../Icon";
import type { Copy, Language } from "../i18n";
import { ApprovalForm, ApprovalList } from "../patches/Approvals";
import { type Approval, approvalsOf, size } from "../patches/model";
import { errorText } from "../SignIn";
import { packageCopy } from "./copy";
import {
  type Draft,
  emptyDraft,
  formatOf,
  newPackage,
  type PackageView,
  parts,
} from "./model";

type Props = {
  tenant: string;
  /** Uploading and archiving; approving needs the other right. */
  manage: boolean;
  approve: boolean;
  t: Copy;
  language: Language;
  csrf: string;
  changes: number;
  fail: (error: unknown) => boolean;
  confirmIdentity: (force?: boolean, margin?: number) => Promise<string>;
};

/** The customer's own installers, and whom each is approved for. */
export function Packages(props: Props) {
  const { tenant, manage, t, language, changes, fail, confirmIdentity } = props;
  const c = packageCopy[language];
  const load = useCallback(
    async () => ({
      packages: await api.packages(tenant),
      overview: props.approve ? await api.patches(tenant) : null,
    }),
    [tenant, props.approve],
  );
  const live = useLive(load, changes, fail);
  const [adding, setAdding] = useState(false);
  const [approving, setApproving] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{
    error: boolean;
    text: string;
  } | null>(null);
  const change = async (
    done: string,
    work: (csrf: string) => Promise<void>,
  ) => {
    setBusy(true);
    setMessage(null);
    try {
      await work(await confirmIdentity());
      setApproving(null);
      setMessage({ error: false, text: done });
    } catch (error) {
      if (!fail(error)) setMessage({ error: true, text: errorText(error, t) });
    } finally {
      await live.reload();
      setBusy(false);
    }
  };
  const missing = live.error instanceof ApiError && live.error.status === 503;
  const overview = live.value?.overview;
  const withdraw = (approval: Approval) =>
    void change(t.saved, (csrf) => api.withdrawPatch(tenant, approval, csrf));
  return (
    <section className="panel scripts-panel" aria-labelledby="packages-title">
      <div className="panel-heading">
        <div className="panel-title">
          <Icon name="box" />
          <h2 id="packages-title">{c.title}</h2>
        </div>
        {manage && live.value && !adding && (
          <button
            type="button"
            className="button primary"
            onClick={() => {
              setMessage(null);
              setAdding(true);
            }}
          >
            {c.add}
          </button>
        )}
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
      {missing ? (
        <p className="muted">{c.off}</p>
      ) : live.error ? (
        <p role="alert" className="form-error">
          {errorText(live.error, t)}
        </p>
      ) : null}
      {!live.value && !live.error && (
        <p className="loading-line">{t.loading}</p>
      )}
      {adding && (
        <Upload
          {...props}
          onClose={() => {
            setAdding(false);
            void live.reload();
          }}
          onAdded={() => {
            setAdding(false);
            setMessage({ error: false, text: c.added });
            void live.reload();
          }}
        />
      )}
      {live.value?.packages.length === 0 && <p className="muted">{c.empty}</p>}
      {live.value && live.value.packages.length > 0 && (
        <ul className="scripts-list">
          {live.value.packages.map((one) => {
            const update = one.update_id && {
              update_id: one.update_id,
              revision: 0,
            };
            const given =
              overview && update && one.status === "ready"
                ? approvalsOf(update, overview.approvals)
                : [];
            const named = `${one.name} ${one.version}`;
            return (
              <li key={one.id}>
                <div>
                  <strong>{named}</strong>
                  {one.status !== "ready" && (
                    <span className="count-badge">
                      {one.status === "archived" ? c.archived : c.unfinished}
                    </span>
                  )}
                  <Facts one={one} language={language} />
                  {given.length > 0 && (
                    <ApprovalList
                      approvals={given}
                      language={language}
                      busy={busy}
                      onWithdraw={withdraw}
                    />
                  )}
                </div>
                {one.status !== "archived" && approving !== one.id && (
                  <div className="scripts-actions">
                    {overview && one.status === "ready" && (
                      <button
                        type="button"
                        className="button"
                        disabled={busy}
                        aria-label={`${c.approve}: ${named}`}
                        onClick={() => {
                          setMessage(null);
                          setApproving(one.id);
                        }}
                      >
                        {c.approve}
                      </button>
                    )}
                    {manage && (
                      <button
                        type="button"
                        className="button"
                        disabled={busy}
                        aria-label={`${one.status === "ready" ? c.archive : c.discard}: ${named}`}
                        onClick={() =>
                          void change(
                            one.status === "ready"
                              ? c.archivedDone
                              : c.discarded,
                            (csrf) => api.archivePackage(tenant, one.id, csrf),
                          )
                        }
                      >
                        {one.status === "ready" ? c.archive : c.discard}
                      </button>
                    )}
                  </div>
                )}
                {overview && update && approving === one.id && (
                  <ApprovalForm
                    title={named}
                    restarts
                    groups={overview.groups}
                    language={language}
                    busy={busy}
                    onCancel={() => setApproving(null)}
                    onApprove={(scope, restart) =>
                      void change(t.saved, (csrf) =>
                        api.approvePatch(
                          tenant,
                          {
                            ...update,
                            level: scope ? "group" : "tenant",
                            scope_id: scope || tenant,
                          },
                          restart,
                          csrf,
                        ),
                      )
                    }
                  />
                )}
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}

function Facts({ one, language }: { one: PackageView; language: Language }) {
  const c = packageCopy[language];
  const facts = [
    one.format.toUpperCase(),
    size(one.size, language),
    one.signer ? c.signedBy(one.signer) : c.notSigned,
    one.operator,
  ].filter(Boolean);
  return (
    <>
      <small className="muted">{facts.join(" · ")}</small>
      {one.arguments.length > 0 && (
        <small className="muted">
          <code>{one.arguments.join(" ")}</code>
        </small>
      )}
      {one.sha256 && (
        <small className="muted">
          {c.digest}: <code title={one.sha256}>{one.sha256.slice(0, 16)}…</code>
        </small>
      )}
    </>
  );
}

function Upload({
  tenant,
  t,
  language,
  fail,
  confirmIdentity,
  onClose,
  onAdded,
}: Props & { onClose: () => void; onAdded: () => void }) {
  const c = packageCopy[language];
  const [draft, setDraft] = useState<Draft>(emptyDraft);
  const [file, setFile] = useState<File | null>(null);
  const [progress, setProgress] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const format = file && formatOf(file.name);
  const edit = (part: Partial<Draft>) => setDraft({ ...draft, ...part });
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    const wanted = newPackage(draft, file);
    if (typeof wanted === "string" || !file) {
      setError(c.problems[typeof wanted === "string" ? wanted : "file"]);
      return;
    }
    setError(null);
    setProgress(c.uploading(0));
    try {
      let csrf = await confirmIdentity();
      const created = await api.createPackage(tenant, wanted, csrf);
      for (const [index, [start, end]] of parts(file.size).entries()) {
        await sendPart(() =>
          api.addPackagePart(
            tenant,
            created.id,
            index,
            file.slice(start, end),
            csrf,
          ),
        );
        setProgress(c.uploading(Math.floor((end / file.size) * 100)));
      }
      setProgress(c.checking);
      // A long upload outlives the first confirmation.
      csrf = await confirmIdentity();
      await api.completePackage(tenant, created.id, csrf);
      onAdded();
    } catch (failure) {
      if (!fail(failure))
        setError(
          failure instanceof ApiError && failure.status === 409
            ? c.conflict
            : failure instanceof ApiError && failure.status === 400
              ? c.refused
              : errorText(failure, t),
        );
    } finally {
      setProgress(null);
    }
  };
  const busy = progress !== null;
  return (
    <form
      ref={editorFocus}
      className="scripts-editor scripts-run"
      onSubmit={(event) => void submit(event)}
    >
      <fieldset disabled={busy}>
        <legend className="sr-only">{c.add}</legend>
        <label className="field">
          <span>{c.file}</span>
          <input
            type="file"
            accept=".msi,.exe"
            required
            onChange={(event) => setFile(event.target.files?.[0] ?? null)}
          />
        </label>
        <div className="scripts-row">
          <label className="field">
            <span>{c.name}</span>
            <input
              value={draft.name}
              maxLength={120}
              required
              onChange={(event) => edit({ name: event.target.value })}
            />
          </label>
          <label className="field">
            <span>{c.version}</span>
            <input
              value={draft.version}
              maxLength={64}
              required
              onChange={(event) => edit({ version: event.target.value })}
            />
          </label>
        </div>
        <label className="field">
          <span>{c.signer}</span>
          <input
            value={draft.unsigned ? "" : draft.signer}
            maxLength={200}
            disabled={draft.unsigned}
            onChange={(event) => edit({ signer: event.target.value })}
          />
        </label>
        <p className="field-hint">{c.signerHint}</p>
        <label className="scripts-check">
          <input
            type="checkbox"
            checked={draft.unsigned}
            onChange={(event) => edit({ unsigned: event.target.checked })}
          />
          {c.unsigned}
        </label>
        {draft.unsigned && <p className="notice">{c.unsignedHint}</p>}
        <label className="field">
          <span>{c.arguments}</span>
          <textarea
            className="scripts-body"
            rows={3}
            spellCheck={false}
            value={draft.arguments}
            onChange={(event) => edit({ arguments: event.target.value })}
          />
        </label>
        <p className="field-hint">{c.argumentsHint[format ?? "exe"]}</p>
        {format === "exe" && (
          <>
            <div className="scripts-row">
              <label className="field">
                <span>{c.detectName}</span>
                <input
                  value={draft.detectName}
                  maxLength={200}
                  required
                  onChange={(event) => edit({ detectName: event.target.value })}
                />
              </label>
              <label className="field">
                <span>{c.detectVersion}</span>
                <input
                  value={draft.detectVersion}
                  maxLength={64}
                  required
                  onChange={(event) =>
                    edit({ detectVersion: event.target.value })
                  }
                />
              </label>
            </div>
            <p className="field-hint">{c.detectHint}</p>
          </>
        )}
        <label className="field">
          <span>{c.codes}</span>
          <input
            value={draft.codes}
            onChange={(event) => edit({ codes: event.target.value })}
          />
        </label>
        <p className="field-hint">{c.codesHint}</p>
      </fieldset>
      {error && (
        <p role="alert" className="form-error">
          {error}
        </p>
      )}
      {progress && <p role="status">{progress}</p>}
      <div className="scripts-actions">
        <button type="submit" className="button primary" disabled={busy}>
          {c.upload}
        </button>
        <button
          type="button"
          className="button"
          disabled={busy}
          onClick={onClose}
        >
          {c.cancel}
        </button>
      </div>
    </form>
  );
}

/** A part may be sent again, so a short interruption does not lose the whole upload. */
async function sendPart(send: () => Promise<void>) {
  for (let attempt = 1; ; attempt++) {
    try {
      return await send();
    } catch (error) {
      const refused =
        error instanceof ApiError && error.status >= 400 && error.status < 500;
      if (refused || attempt === 4) throw error;
      await new Promise((resolve) => setTimeout(resolve, 2000 * attempt));
    }
  }
}
