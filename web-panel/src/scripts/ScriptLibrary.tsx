import { type FormEvent, useCallback, useId, useRef, useState } from "react";
import { ApiError, api } from "../api";
import { moment } from "../devices/labels";
import { useLive } from "../devices/useLive";
import { editorFocus } from "../editorFocus";
import { Icon } from "../Icon";
import type { Copy, Language } from "../i18n";
import { errorText } from "../SignIn";
import { languageNames, scriptCopy } from "./copy";
import {
  type Draft,
  draftFor,
  draftProblem,
  emptyDraft,
  LANGUAGES,
  type Parameter,
  type ScriptLanguage,
  type ScriptSummary,
  type ScriptView,
  versionSpec,
} from "./model";

type Props = {
  tenant: string;
  /** Without the right to write, the library is only listed. */
  manage: boolean;
  t: Copy;
  language: Language;
  changes: number;
  fail: (error: unknown) => boolean;
  confirmIdentity: (force?: boolean, margin?: number) => Promise<string>;
};

type Editing = { script: ScriptView | null; shown: number; draft: Draft };

/** The customer's scripts and their editor. */
export function ScriptLibrary(props: Props) {
  const { tenant, manage, t, language, changes, fail } = props;
  const c = scriptCopy[language];
  const load = useCallback(() => api.scripts(tenant), [tenant]);
  const live = useLive(load, changes, fail);
  const [archived, setArchived] = useState(false);
  const [editing, setEditing] = useState<Editing | null>(null);
  const [message, setMessage] = useState<{
    error: boolean;
    text: string;
  } | null>(null);
  const [busy, setBusy] = useState(false);
  const report = (error: unknown) => {
    if (fail(error)) return;
    const conflict = error instanceof ApiError && error.status === 409;
    setMessage({
      error: true,
      text: conflict ? c.conflict : errorText(error, t),
    });
  };

  const show = async (script: string, version?: number) => {
    setMessage(null);
    try {
      const view = await api.script(tenant, script);
      const shown = version ?? view.version;
      const content = await api.scriptVersion(tenant, script, shown);
      setEditing({ script: view, shown, draft: draftFor(view, content) });
    } catch (error) {
      report(error);
    }
  };

  const change = async (work: (csrf: string) => Promise<ScriptView>) => {
    if (busy) return;
    setBusy(true);
    setMessage(null);
    try {
      await work(await props.confirmIdentity());
      setEditing(null);
      setMessage({ error: false, text: c.saved });
      await live.reload();
    } catch (error) {
      report(error);
    } finally {
      setBusy(false);
    }
  };

  const save = (state: Editing) => {
    const problem = draftProblem(state.draft);
    if (problem) {
      setMessage({ error: true, text: c.problems[problem] });
      return;
    }
    const { draft, script } = state;
    const version = versionSpec(draft);
    void change(async (csrf) => {
      if (!script)
        return api.createScript(
          tenant,
          { name: draft.name, description: draft.description, version },
          csrf,
        );
      if (
        draft.name.trim() !== script.name ||
        draft.description.trim() !== script.description
      )
        await api.changeScript(
          tenant,
          script.id,
          {
            name: draft.name,
            description: draft.description,
            archived: script.archived,
          },
          csrf,
        );
      return api.addScriptVersion(
        tenant,
        script.id,
        { base: script.version, version },
        csrf,
      );
    });
  };

  const archive = (script: ScriptSummary) =>
    void change((csrf) =>
      api.changeScript(
        tenant,
        script.id,
        {
          name: script.name,
          description: script.description,
          archived: !script.archived,
        },
        csrf,
      ),
    );

  const listed = (live.value ?? []).filter(
    (script) => archived || !script.archived,
  );
  return (
    <section className="panel scripts-panel" aria-labelledby="scripts-title">
      <div className="panel-heading">
        <div className="panel-title">
          <Icon name="script" />
          <h2 id="scripts-title">{c.library}</h2>
        </div>
        {manage && !editing && (
          <button
            type="button"
            className="button primary"
            onClick={() => {
              setMessage(null);
              setEditing({ script: null, shown: 0, draft: emptyDraft() });
            }}
          >
            {c.create}
          </button>
        )}
      </div>
      <p className="panel-description">{c.libraryHint}</p>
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
      {editing ? (
        <Editor
          key={`${editing.script?.id ?? "new"}-${editing.shown}`}
          editing={editing}
          language={language}
          busy={busy}
          onChange={(draft) => setEditing({ ...editing, draft })}
          onLoad={(version) =>
            editing.script && void show(editing.script.id, version)
          }
          onSave={() => save(editing)}
          onCancel={() => {
            setEditing(null);
            setMessage(null);
          }}
        />
      ) : (
        live.value && (
          <>
            {live.value.some((script) => script.archived) && (
              <label className="scripts-archived">
                <input
                  type="checkbox"
                  checked={archived}
                  onChange={(event) => setArchived(event.target.checked)}
                />
                {c.showArchived}
              </label>
            )}
            {listed.length === 0 ? (
              <p className="muted">{c.empty}</p>
            ) : (
              <ul className="scripts-list">
                {listed.map((script) => (
                  <li key={script.id}>
                    <div>
                      <strong>{script.name}</strong>
                      {script.archived && (
                        <span className="count-badge">{c.archived}</span>
                      )}
                      <small className="muted">
                        {languageNames[script.language]} ·{" "}
                        {c.version(script.version)} · {c.updated}:{" "}
                        {moment(script.updated_at, language)}
                      </small>
                      {script.description && <p>{script.description}</p>}
                    </div>
                    {manage && (
                      <div className="scripts-actions">
                        {!script.archived && (
                          <button
                            type="button"
                            className="button"
                            aria-label={`${c.edit}: ${script.name}`}
                            onClick={() => void show(script.id)}
                          >
                            {c.edit}
                          </button>
                        )}
                        <button
                          type="button"
                          className="button"
                          disabled={busy}
                          aria-label={`${script.archived ? c.restore : c.archive}: ${script.name}`}
                          onClick={() => archive(script)}
                        >
                          {script.archived ? c.restore : c.archive}
                        </button>
                      </div>
                    )}
                  </li>
                ))}
              </ul>
            )}
          </>
        )
      )}
    </section>
  );
}

function Editor({
  editing,
  language,
  busy,
  onChange,
  onLoad,
  onSave,
  onCancel,
}: {
  editing: Editing;
  language: Language;
  busy: boolean;
  onChange: (draft: Draft) => void;
  onLoad: (version: number) => void;
  onSave: () => void;
  onCancel: () => void;
}) {
  const c = scriptCopy[language];
  const id = useId();
  const { draft, script, shown } = editing;
  // Rows keep their identity while names are typed or rows removed.
  const keys = useRef(draft.parameters.map((_, index) => index));
  const next = useRef(draft.parameters.length);
  const edit = (part: Partial<Draft>) => onChange({ ...draft, ...part });
  const parameter = (index: number, part: Partial<Parameter>) =>
    edit({
      parameters: draft.parameters.map((item, at) =>
        at === index ? { ...item, ...part } : item,
      ),
    });
  const submit = (event: FormEvent) => {
    event.preventDefault();
    onSave();
  };
  return (
    <form ref={editorFocus} className="scripts-editor" onSubmit={submit}>
      <fieldset disabled={busy}>
        <legend className="sr-only">{script?.name ?? c.create}</legend>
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
          <span>{c.description}</span>
          <input
            value={draft.description}
            maxLength={1000}
            onChange={(event) => edit({ description: event.target.value })}
          />
        </label>
        <div className="scripts-row">
          <label className="field">
            <span>{c.language}</span>
            <select
              value={draft.language}
              onChange={(event) =>
                edit({ language: event.target.value as ScriptLanguage })
              }
            >
              {LANGUAGES.map((name) => (
                <option key={name} value={name}>
                  {languageNames[name]}
                </option>
              ))}
            </select>
          </label>
          <label className="field">
            <span>{c.timeout}</span>
            <input
              type="number"
              min={1}
              max={3600}
              required
              value={draft.timeout}
              onChange={(event) => edit({ timeout: event.target.value })}
            />
          </label>
        </div>
        <label className="field">
          <span>{c.body}</span>
          <textarea
            className="scripts-body"
            value={draft.body}
            rows={16}
            spellCheck={false}
            required
            aria-describedby={`${id}-body`}
            onChange={(event) => edit({ body: event.target.value })}
          />
        </label>
        <p id={`${id}-body`} className="field-hint">
          {c.bodyHint}
        </p>
        <fieldset className="scripts-parameters">
          <legend>{c.parameters}</legend>
          {draft.parameters.map((item, index) => (
            <div key={keys.current[index]} className="scripts-parameter">
              <label className="field">
                <span>{c.parameterName}</span>
                <input
                  value={item.name}
                  maxLength={64}
                  required
                  onChange={(event) =>
                    parameter(index, { name: event.target.value })
                  }
                />
              </label>
              <label className="field">
                <span>{c.parameterLabel}</span>
                <input
                  value={item.label}
                  maxLength={120}
                  onChange={(event) =>
                    parameter(index, { label: event.target.value })
                  }
                />
              </label>
              <label className="field">
                <span>{c.parameterDefault}</span>
                <input
                  value={item.secret ? "" : (item.default ?? "")}
                  disabled={item.secret}
                  maxLength={1024}
                  onChange={(event) =>
                    parameter(index, { default: event.target.value })
                  }
                />
              </label>
              <label className="scripts-check">
                <input
                  type="checkbox"
                  checked={item.required}
                  onChange={(event) =>
                    parameter(index, { required: event.target.checked })
                  }
                />
                {c.required}
              </label>
              <label className="scripts-check">
                <input
                  type="checkbox"
                  checked={item.secret}
                  onChange={(event) =>
                    parameter(index, {
                      secret: event.target.checked,
                      default: undefined,
                    })
                  }
                />
                {c.secret}
              </label>
              <button
                type="button"
                className="button"
                onClick={() => {
                  keys.current.splice(index, 1);
                  edit({
                    parameters: draft.parameters.filter(
                      (_, at) => at !== index,
                    ),
                  });
                }}
              >
                {c.removeParameter(item.name)}
              </button>
            </div>
          ))}
          <p className="field-hint">{c.secretHint}</p>
          <button
            type="button"
            className="button"
            onClick={() => {
              keys.current.push(next.current++);
              edit({
                parameters: [
                  ...draft.parameters,
                  { name: "", label: "", required: false, secret: false },
                ],
              });
            }}
          >
            {c.addParameter}
          </button>
        </fieldset>
        <label className="field">
          <span>{c.note}</span>
          <input
            value={draft.note}
            maxLength={200}
            onChange={(event) => edit({ note: event.target.value })}
          />
        </label>
        <div className="scripts-actions">
          <button type="submit" className="button primary">
            {busy ? c.saving : script ? c.saveVersion : c.save}
          </button>
          <button type="button" className="button" onClick={onCancel}>
            {c.cancel}
          </button>
        </div>
      </fieldset>
      {script && (
        <section aria-labelledby={`${id}-versions`}>
          <h3 id={`${id}-versions`}>{c.history}</h3>
          <ul className="scripts-list">
            {script.versions.map((version) => (
              <li key={version.version}>
                <div>
                  <strong>{c.version(version.version)}</strong>
                  <small className="muted">
                    {moment(version.created_at, language)}
                    {version.created_by && ` · ${version.created_by}`} ·{" "}
                    <code title={version.sha256}>
                      {version.sha256.slice(0, 12)}
                    </code>
                  </small>
                  {version.note && <p>{version.note}</p>}
                </div>
                {version.version === shown ? (
                  <span className="count-badge">{c.shown}</span>
                ) : (
                  <button
                    type="button"
                    className="button"
                    disabled={busy}
                    onClick={() => onLoad(version.version)}
                  >
                    {c.load(version.version)}
                  </button>
                )}
              </li>
            ))}
          </ul>
        </section>
      )}
    </form>
  );
}
