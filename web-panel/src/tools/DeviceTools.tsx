import { type FormEvent, useEffect, useRef, useState } from "react";
import type { DeviceSummary } from "../api";
import { Icon } from "../Icon";
import type { Copy, Language } from "../i18n";
import { errorText } from "../SignIn";
import {
  type Choice,
  connectTerminal,
  type Notice,
  powerful,
  type Terminal,
} from "../terminal/connection";
import { terminalCopy } from "../terminal/copy";
import { type Question, toolsCopy } from "./copy";
import { FileView } from "./FileView";
import { SystemView } from "./SystemView";
import { scopeOf, ToolsClosed, ToolsError, ToolsSession } from "./session";

type Props = {
  tenant: string;
  device: DeviceSummary;
  view: "files" | "system";
  t: Copy;
  language: Language;
  fail: (error: unknown) => boolean;
  confirmIdentity: (force?: boolean, margin?: number) => Promise<string>;
};

type Phase =
  | { at: "idle"; text?: string; error?: boolean }
  | { at: "connecting" }
  | { at: "choosing"; choices: Choice[] }
  | { at: "opening"; choice: Choice }
  | { at: "open"; choice: Choice };
type Logged = { key: number; text: string; result: string; ok: boolean };

/** Runs a change and writes down how it ended; tells whether it was done. */
export type Perform = (
  text: string,
  work: (signal: AbortSignal) => Promise<unknown>,
) => Promise<boolean>;
/** Asks before something that cannot be undone. */
export type Confirm = (question: Question) => Promise<boolean>;

/** Files, or processes and services; both pages share one session with the device. */
export function DeviceTools(props: Props) {
  const { tenant, device, view, t, language, fail, confirmIdentity } = props;
  const c = toolsCopy[language];
  const ended = terminalCopy[language].ended;
  const [phase, setPhase] = useState<Phase>({ at: "idle" });
  const [log, setLog] = useState<Logged[]>([]);
  const [question, setQuestion] = useState<
    (Question & { answer: (yes: boolean) => void }) | null
  >(null);
  const socket = useRef<Terminal | null>(null);
  const session = useRef<ToolsSession | null>(null);
  const mounted = useRef(true);
  const count = useRef(0);
  const working = useRef<AbortController | null>(null);

  const drop = () => {
    session.current?.close();
    session.current = null;
    socket.current?.close();
    socket.current = null;
  };
  // Leaving both pages ends the session.
  // biome-ignore lint/correctness/useExhaustiveDependencies: only the refs matter
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      drop();
    };
  }, []);

  const finish = (text: string, error: boolean) => {
    drop();
    setPhase({ at: "idle", text, error });
  };
  const noticed = (notice: Notice) => {
    if (notice.type === "choices")
      setPhase({ at: "choosing", choices: notice.choices });
    else if (notice.type === "ended")
      finish(ended(notice.reason), notice.reason !== "closed");
    else
      setPhase((phase) =>
        phase.at === "opening" ? { at: "open", choice: phase.choice } : phase,
      );
  };
  const connect = async () => {
    setPhase({ at: "connecting" });
    try {
      const token = await confirmIdentity();
      if (!mounted.current) return;
      const channel = connectTerminal(
        tenant,
        device.id,
        token,
        {
          notice: noticed,
          output: (data) =>
            session.current?.receive(
              data.buffer.slice(
                data.byteOffset,
                data.byteOffset + data.byteLength,
              ) as ArrayBuffer,
            ),
          text: (text) => session.current?.receive(text),
        },
        "tools",
      );
      socket.current = channel;
      session.current = new ToolsSession((message) => channel.send(message));
    } catch (error) {
      if (!fail(error))
        setPhase({ at: "idle", text: errorText(error, t), error: true });
    }
  };
  const perform: Perform = async (text, work) => {
    const key = count.current++;
    const note = (result: string, ok: boolean) => {
      if (mounted.current)
        setLog((log) =>
          [
            { key, text, result, ok },
            ...log.filter((x) => x.key !== key),
          ].slice(0, 100),
        );
    };
    const stop = new AbortController();
    working.current = stop;
    try {
      await work(stop.signal);
      note(c.done, true);
      return true;
    } catch (error) {
      note(
        error instanceof ToolsError
          ? c.problems[error.problem]
          : error instanceof ToolsClosed
            ? c.unknown
            : error instanceof DOMException && error.name === "AbortError"
              ? c.stopped
              : error instanceof Error && error.message
                ? error.message
                : c.problems.unavailable,
        false,
      );
      return false;
    }
  };
  const confirm: Confirm = (question) =>
    new Promise((resolve) => setQuestion({ ...question, answer: resolve }));

  const off = !device.capabilities.includes("tools.open");
  const open = phase.at === "open" ? phase.choice : null;
  const scope = open ? scopeOf(open.shell) : null;
  return (
    <div className="scripts-page">
      <section className="panel scripts-panel" aria-labelledby="tools-title">
        <div className="panel-heading">
          <div className="panel-title">
            <Icon name={view === "files" ? "folder" : "activity"} />
            <h2 id="tools-title">{c[view]}</h2>
          </div>
          {open ? (
            <button
              type="button"
              className="button"
              onClick={() => finish(ended("closed"), false)}
            >
              {c.close}
            </button>
          ) : (
            (phase.at === "idle" || phase.at === "connecting") &&
            !off &&
            device.online && (
              <button
                type="button"
                className="button primary"
                disabled={phase.at === "connecting"}
                onClick={() => void connect()}
              >
                {phase.at === "connecting" ? c.connecting : c.connect}
              </button>
            )
          )}
        </div>
        <p className="panel-description">
          {open ? c.as(open.identity) : c.hint}
        </p>
        {phase.at === "idle" && phase.text && (
          <p
            role={phase.error ? "alert" : "status"}
            className={phase.error ? "form-error" : "notice"}
          >
            {phase.text}
          </p>
        )}
        {phase.at === "idle" && (off || !device.online) && (
          <p className="muted">{off ? c.off : c.offline}</p>
        )}
        {phase.at === "choosing" && (
          <AccountForm
            choices={phase.choices}
            platform={device.platform}
            language={language}
            onCancel={() => finish(ended("closed"), false)}
            onOpen={(choice) => {
              setPhase({ at: "opening", choice });
              socket.current?.open(choice, 80, 25);
            }}
          />
        )}
        {phase.at === "opening" && (
          <p className="loading-line">{c.connecting}</p>
        )}
        {scope && session.current && (
          <>
            <div hidden={view !== "files"}>
              {scope.read ? (
                <FileView
                  session={session.current}
                  write={scope.write}
                  c={c}
                  language={language}
                  perform={perform}
                  confirm={confirm}
                  onStop={() => working.current?.abort()}
                />
              ) : (
                <p className="muted">{c.notGranted}</p>
              )}
            </div>
            <div hidden={view !== "system"}>
              {scope.system ? (
                <SystemView
                  session={session.current}
                  shown={view === "system"}
                  c={c}
                  language={language}
                  perform={perform}
                  confirm={confirm}
                />
              ) : (
                <p className="muted">{c.notGranted}</p>
              )}
            </div>
          </>
        )}
      </section>
      {log.length > 0 && (
        <section className="panel scripts-panel" aria-labelledby="tools-log">
          <div className="panel-heading">
            <div className="panel-title">
              <Icon name="list" />
              <h2 id="tools-log">{c.log}</h2>
            </div>
          </div>
          <ul className="scripts-devices tools-log" aria-live="polite">
            {log.map((item) => (
              <li key={item.key}>
                {item.text}:{" "}
                <span className={item.ok ? "check-state ok" : "check-state"}>
                  {item.result}
                </span>
              </li>
            ))}
          </ul>
        </section>
      )}
      {question && (
        <ConfirmDialog
          question={question}
          cancel={c.cancel}
          onAnswer={(yes) => {
            setQuestion(null);
            question.answer(yes);
          }}
        />
      )}
    </div>
  );
}

function AccountForm({
  choices,
  platform,
  language,
  onOpen,
  onCancel,
}: {
  choices: Choice[];
  platform: "windows" | "linux";
  language: Language;
  onOpen: (choice: Choice) => void;
  onCancel: () => void;
}) {
  const c = toolsCopy[language];
  const shared = terminalCopy[language];
  const [runAs, setRunAs] = useState(choices[0]?.run_as ?? "");
  const choice = choices.find((item) => item.run_as === runAs);
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (choice) onOpen(choice);
  };
  return (
    <form className="scripts-editor scripts-run" onSubmit={submit}>
      <label className="field">
        <span>{c.account}</span>
        <select
          value={runAs}
          onChange={(event) => setRunAs(event.target.value)}
        >
          {choices.map((item) => (
            <option key={item.run_as} value={item.run_as}>
              {shared.runAs[item.run_as]?.(item.identity) ?? item.identity}
            </option>
          ))}
        </select>
      </label>
      {choice && powerful(choice, platform) && (
        <p className="notice">{shared.power}</p>
      )}
      <div className="scripts-actions">
        <button type="submit" className="button primary" disabled={!choice}>
          {c.open}
        </button>
        <button type="button" className="button" onClick={onCancel}>
          {c.cancel}
        </button>
      </div>
    </form>
  );
}

function ConfirmDialog({
  question,
  cancel,
  onAnswer,
}: {
  question: Question;
  cancel: string;
  onAnswer: (yes: boolean) => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const opener = useRef<Element | null>(document.activeElement);
  const answer = useRef(false);
  useEffect(() => {
    if (!dialog.current?.open) dialog.current?.showModal();
  }, []);
  return (
    <dialog
      ref={dialog}
      className="confirm-dialog"
      aria-labelledby="tools-confirm-title"
      aria-describedby="tools-confirm-text"
      onClose={() => {
        const target = opener.current;
        onAnswer(answer.current);
        if (target instanceof HTMLElement && target.isConnected) target.focus();
      }}
    >
      <h2 id="tools-confirm-title">{question.title}</h2>
      <p id="tools-confirm-text">{question.text}</p>
      <div className="dialog-actions">
        <button
          type="button"
          className="button secondary"
          onClick={() => dialog.current?.close()}
        >
          {cancel}
        </button>
        <button
          type="button"
          className="button danger"
          onClick={() => {
            answer.current = true;
            dialog.current?.close();
          }}
        >
          {question.action}
        </button>
      </div>
    </dialog>
  );
}
