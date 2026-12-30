import type { Terminal as Screen } from "@xterm/xterm";
import {
  type FormEvent,
  useCallback,
  useEffect,
  useRef,
  useState,
} from "react";
import { api, type DeviceSummary } from "../api";
import { moment } from "../devices/labels";
import { useLive } from "../devices/useLive";
import { Icon } from "../Icon";
import type { Copy, Language } from "../i18n";
import { errorText } from "../SignIn";
import {
  accountsOf,
  type Choice,
  connectTerminal,
  type Notice,
  powerful,
  shellsOf,
  type Terminal,
} from "./connection";
import { terminalCopy } from "./copy";

type Props = {
  tenant: string;
  device: DeviceSummary;
  t: Copy;
  language: Language;
  csrf: string;
  changes: number;
  fail: (error: unknown) => boolean;
  confirmIdentity: (force?: boolean, margin?: number) => Promise<string>;
};

type Phase =
  | { at: "idle"; text?: string; error?: boolean }
  | { at: "connecting" }
  | { at: "choosing"; choices: Choice[] }
  | { at: "open"; choice: Choice };

/** One terminal on the device, and the latest ones. */
export function DeviceTerminal(props: Props) {
  const { tenant, device, t, language, csrf, changes, fail, confirmIdentity } =
    props;
  const c = terminalCopy[language];
  const [phase, setPhase] = useState<Phase>({ at: "idle" });
  const terminal = useRef<Terminal | null>(null);
  const shown = useRef<(data: Uint8Array) => void>(() => {});
  const mounted = useRef(true);
  const load = useCallback(
    () => api.terminals(tenant, device.id),
    [tenant, device.id],
  );
  const history = useLive(load, changes, fail, 30_000);
  const { reload } = history;
  // Leaving the page ends the terminal.
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      terminal.current?.close();
      terminal.current = null;
    };
  }, []);

  const finish = (text: string, error: boolean) => {
    terminal.current?.close();
    terminal.current = null;
    setPhase({ at: "idle", text, error });
    void reload();
  };
  const noticed = (notice: Notice) => {
    if (notice.type === "choices")
      setPhase({ at: "choosing", choices: notice.choices });
    else if (notice.type === "ended") {
      const exited = notice.reason === "exited";
      finish(
        exited ? c.exited(notice.exit_code) : c.ended(notice.reason),
        !exited && notice.reason !== "closed",
      );
    } else void reload();
  };
  const connect = async () => {
    setPhase({ at: "connecting" });
    try {
      const token = await confirmIdentity();
      if (!mounted.current) return;
      terminal.current = connectTerminal(tenant, device.id, token, {
        notice: noticed,
        output: (data) => shown.current(data),
      });
    } catch (error) {
      if (!fail(error))
        setPhase({ at: "idle", text: errorText(error, t), error: true });
    }
  };
  const stop = async (id: string) => {
    try {
      await api.stopTerminal(tenant, device.id, id, csrf);
      if (phase.at === "idle") setPhase({ at: "idle", text: c.stopped });
      void reload();
    } catch (error) {
      if (!fail(error) && phase.at === "idle")
        setPhase({ at: "idle", text: errorText(error, t), error: true });
    }
  };
  const off = !device.capabilities.includes("terminal.open");
  return (
    <div className="scripts-page">
      <section className="panel scripts-panel" aria-labelledby="terminal-title">
        <div className="panel-heading">
          <div className="panel-title">
            <Icon name="terminal" />
            <h2 id="terminal-title">{c.title}</h2>
          </div>
          {phase.at === "open" ? (
            <button
              type="button"
              className="button"
              onClick={() => finish(c.ended("closed"), false)}
            >
              {c.close}
            </button>
          ) : (
            phase.at !== "choosing" &&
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
        <p className="panel-description">{c.hint}</p>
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
          <ChoiceForm
            choices={phase.choices}
            platform={device.platform}
            language={language}
            onCancel={() => finish(c.ended("closed"), false)}
            onOpen={(choice) => setPhase({ at: "open", choice })}
          />
        )}
        {phase.at === "open" && terminal.current && (
          <TerminalScreen
            terminal={terminal.current}
            choice={phase.choice}
            shown={shown}
            language={language}
          />
        )}
      </section>
      <section
        className="panel scripts-panel"
        aria-labelledby="terminal-history"
      >
        <div className="panel-heading">
          <div className="panel-title">
            <Icon name="clock" />
            <h2 id="terminal-history">{c.history}</h2>
          </div>
        </div>
        {history.error ? (
          <p role="alert" className="form-error">
            {errorText(history.error, t)}
          </p>
        ) : null}
        {!history.value && !history.error && (
          <p className="loading-line">{t.loading}</p>
        )}
        {history.value?.length === 0 && <p className="muted">{c.empty}</p>}
        {history.value && history.value.length > 0 && (
          <ul className="scripts-list">
            {history.value.map((item) => (
              <li key={item.id}>
                <div>
                  <strong>
                    {c.shells[item.shell] ?? item.shell}, {item.identity}
                  </strong>
                  {item.ending === null && (
                    <span className="count-badge">{c.openNow}</span>
                  )}
                  <small className="muted">
                    {moment(item.opened_at, language)}
                    {item.operator && ` · ${item.operator}`}
                    {item.ending !== null &&
                      ` · ${item.ending === "exited" ? c.exited(item.exit_code) : c.ended(item.ending)}`}
                  </small>
                </div>
                {item.ending === null && (
                  <button
                    type="button"
                    className="button"
                    aria-label={`${c.stop}: ${item.identity}, ${moment(item.opened_at, language)}`}
                    onClick={() => void stop(item.id)}
                  >
                    {c.stop}
                  </button>
                )}
              </li>
            ))}
          </ul>
        )}
      </section>
    </div>
  );
}

function ChoiceForm({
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
  const c = terminalCopy[language];
  const shells = shellsOf(choices);
  const [shell, setShell] = useState(shells[0] ?? "");
  const [runAs, setRunAs] = useState(choices[0]?.run_as ?? "");
  const accounts = accountsOf(choices, shell);
  const choice = accounts.find((item) => item.run_as === runAs) ?? accounts[0];
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (choice) onOpen(choice);
  };
  return (
    <form className="scripts-editor scripts-run" onSubmit={submit}>
      <div className="scripts-row">
        <label className="field">
          <span>{c.shell}</span>
          <select
            value={shell}
            onChange={(event) => setShell(event.target.value)}
          >
            {shells.map((item) => (
              <option key={item} value={item}>
                {c.shells[item] ?? item}
              </option>
            ))}
          </select>
        </label>
        <label className="field">
          <span>{c.account}</span>
          <select
            value={choice?.run_as ?? ""}
            onChange={(event) => setRunAs(event.target.value)}
          >
            {accounts.map((item) => (
              <option key={item.run_as} value={item.run_as}>
                {c.runAs[item.run_as]?.(item.identity) ?? item.identity}
              </option>
            ))}
          </select>
        </label>
      </div>
      {choice && powerful(choice, platform) && (
        <p className="notice">{c.power}</p>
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

function TerminalScreen({
  terminal,
  choice,
  shown,
  language,
}: {
  terminal: Terminal;
  choice: Choice;
  shown: { current: (data: Uint8Array) => void };
  language: Language;
}) {
  const c = terminalCopy[language];
  const place = useRef<HTMLDivElement>(null);
  const after = useRef<HTMLParagraphElement>(null);
  const running = useRef<Screen | null>(null);
  // Off by default: with it on, text from a phone keyboard or dictation does not arrive.
  const [reader, setReader] = useState(false);
  const label = c.screen(
    c.shells[choice.shell] ?? choice.shell,
    choice.identity,
  );
  // biome-ignore lint/correctness/useExhaustiveDependencies: the screen lives as long as its terminal
  useEffect(() => {
    let active = true;
    let screen: Screen | undefined;
    let observer: ResizeObserver | undefined;
    // Loaded only when somebody opens a terminal.
    void Promise.all([
      import("@xterm/xterm"),
      import("@xterm/addon-fit"),
      import("@xterm/xterm/css/xterm.css"),
    ]).then(([library, { FitAddon }]) => {
      if (!active || !place.current) return;
      screen = new library.Terminal({
        cursorBlink: !matchMedia("(prefers-reduced-motion: reduce)").matches,
        fontFamily: 'Consolas, "DejaVu Sans Mono", Menlo, monospace',
        fontSize: 14,
        scrollback: 5000,
        theme: { background: "#0b111c", foreground: "#e3eaf5" },
      });
      running.current = screen;
      const fit = new FitAddon();
      screen.loadAddon(fit);
      screen.open(place.current);
      fit.fit();
      // Every other key belongs to the shell, so one has to lead out of it.
      let leaving = false;
      screen.attachCustomKeyEventHandler((event) => {
        if (event.key !== "F6" || !(event.shiftKey || leaving)) return true;
        event.preventDefault();
        // The screen has to see the key released before the focus goes.
        if (event.type === "keyup") after.current?.focus();
        leaving = event.type !== "keyup";
        return false;
      });
      shown.current = (data) =>
        screen?.write(data, () => terminal.taken(data.length));
      screen.onData((text) => terminal.type(text));
      screen.onResize(({ cols, rows }) => terminal.resize(cols, rows));
      terminal.open(choice, Math.max(2, screen.cols), Math.max(1, screen.rows));
      screen.focus();
      observer = new ResizeObserver(() => fit.fit());
      observer.observe(place.current);
    });
    return () => {
      active = false;
      shown.current = () => {};
      observer?.disconnect();
      running.current = null;
      screen?.dispose();
    };
  }, [terminal]);
  return (
    <>
      <section
        ref={place}
        className="terminal-screen"
        translate="no"
        aria-label={label}
      />
      <p ref={after} tabIndex={-1} className="field-hint">
        {label}. {c.leave}
      </p>
      <label className="scripts-check">
        <input
          type="checkbox"
          checked={reader}
          onChange={(event) => {
            setReader(event.target.checked);
            if (running.current)
              running.current.options.screenReaderMode = event.target.checked;
          }}
        />
        {c.reader}
      </label>
    </>
  );
}
