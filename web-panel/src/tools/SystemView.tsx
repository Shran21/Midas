import { useCallback, useEffect, useState } from "react";
import { bytes } from "../devices/labels";
import type { Language } from "../i18n";
import type { ToolsCopy } from "./copy";
import type { Confirm, Perform } from "./DeviceTools";
import {
  type Process,
  type Service,
  type ServiceAction,
  ToolsError,
  type ToolsSession,
} from "./session";

export function SystemView({
  session,
  shown,
  c,
  language,
  perform,
  confirm,
}: {
  session: ToolsSession;
  /** Loaded when the operator first looks here. */
  shown: boolean;
  c: ToolsCopy;
  language: Language;
  perform: Perform;
  confirm: Confirm;
}) {
  const [kind, setKind] = useState<"processes" | "services">("services");
  const [processes, setProcesses] = useState<Process[] | null>(null);
  const [services, setServices] = useState<Service[] | null>(null);
  const [query, setQuery] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const load = useCallback(
    async (kind: "processes" | "services") => {
      setBusy(true);
      setError(null);
      try {
        if (kind === "processes") setProcesses(await session.processes());
        else setServices(await session.services());
      } catch (failure) {
        if (failure instanceof ToolsError)
          setError(c.problems[failure.problem]);
      } finally {
        setBusy(false);
      }
    },
    [session, c],
  );
  useEffect(() => {
    if (shown) void load(kind);
  }, [shown, kind, load]);
  const work = async (text: string, job: () => Promise<unknown>) => {
    setBusy(true);
    await perform(text, job);
    await load(kind);
  };
  const end = async (process: Process) => {
    if (await confirm(c.confirm.process(process.name, process.pid)))
      await work(`${c.end}: ${process.name} (${process.pid})`, () =>
        session.change({
          type: "end_process",
          pid: process.pid,
          started: process.started,
        }),
      );
  };
  const change = async (service: Service, action: ServiceAction) => {
    const text = c.service[action];
    if (
      action === "start" ||
      (await confirm(c.confirm.service(service.label, text)))
    )
      await work(`${text}: ${service.label}`, () =>
        session.change({ type: "service", name: service.name, action }),
      );
  };
  const wanted = query.trim().toLocaleLowerCase(language);
  const matches = (...texts: (string | null)[]) =>
    texts.some((text) => text?.toLocaleLowerCase(language).includes(wanted));
  return (
    <>
      <div className="tools-path">
        <fieldset className="kind-switch" aria-label={c.system}>
          {(["services", "processes"] as const).map((item) => (
            <button
              key={item}
              type="button"
              aria-pressed={kind === item}
              onClick={() => setKind(item)}
            >
              {c[item]}
            </button>
          ))}
        </fieldset>
        <label className="field">
          <span>{c.search}</span>
          <input
            type="search"
            value={query}
            onChange={(event) => setQuery(event.target.value)}
          />
        </label>
        <button
          type="button"
          className="button"
          disabled={busy}
          onClick={() => void load(kind)}
        >
          {c.refresh}
        </button>
      </div>
      {error && (
        <p role="alert" className="form-error">
          {error}
        </p>
      )}
      {kind === "services" && services && (
        <div className="table-scroll">
          <table className="device-table tools-table">
            <thead>
              <tr>
                <th scope="col">{c.name}</th>
                <th scope="col">{c.state}</th>
                <th scope="col">{c.startup}</th>
                <th scope="col">
                  <span className="sr-only">{c.actions}</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {services
                .filter((item) => matches(item.name, item.label))
                .map((item) => (
                  <tr key={item.name}>
                    <td>
                      {item.label || item.name}{" "}
                      <small className="muted">{item.name}</small>
                    </td>
                    <td>{c.states[item.state] ?? item.state}</td>
                    <td>{item.automatic ? c.automatic : c.manual}</td>
                    <td>
                      {(item.state === "running"
                        ? (["restart", "stop"] as const)
                        : (["start"] as const)
                      ).map((action) => (
                        <button
                          key={action}
                          type="button"
                          className="button"
                          disabled={busy}
                          aria-label={`${c.service[action]}: ${item.label || item.name}`}
                          onClick={() => void change(item, action)}
                        >
                          {c.service[action]}
                        </button>
                      ))}
                    </td>
                  </tr>
                ))}
            </tbody>
          </table>
        </div>
      )}
      {kind === "processes" && processes && (
        <div className="table-scroll">
          <table className="device-table tools-table">
            <thead>
              <tr>
                <th scope="col">{c.name}</th>
                <th scope="col">{c.user}</th>
                <th scope="col">{c.memory}</th>
                <th scope="col">{c.cpu}</th>
                <th scope="col">
                  <span className="sr-only">{c.actions}</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {processes
                .filter((item) =>
                  matches(item.name, item.user, String(item.pid)),
                )
                .map((item) => (
                  <tr key={`${item.pid}-${item.started}`}>
                    <td>
                      {item.name} <small className="muted">{item.pid}</small>
                    </td>
                    <td>{item.user ?? "—"}</td>
                    <td>{bytes(item.memory, language)}</td>
                    <td>{c.seconds(item.cpu_seconds)}</td>
                    <td>
                      <button
                        type="button"
                        className="button"
                        disabled={busy}
                        aria-label={`${c.end}: ${item.name} (${item.pid})`}
                        onClick={() => void end(item)}
                      >
                        {c.end}
                      </button>
                    </td>
                  </tr>
                ))}
            </tbody>
          </table>
        </div>
      )}
    </>
  );
}
