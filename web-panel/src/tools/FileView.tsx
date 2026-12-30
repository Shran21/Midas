import {
  type FormEvent,
  useCallback,
  useEffect,
  useRef,
  useState,
} from "react";
import { bytes, moment } from "../devices/labels";
import type { Language } from "../i18n";
import type { ToolsCopy } from "./copy";
import type { Confirm, Perform } from "./DeviceTools";
import {
  type Entry,
  joined,
  type Listing,
  ToolsError,
  type ToolsSession,
} from "./session";

/** Larger downloads go straight to disk where the browser can do that. */
const MEMORY_LIMIT = 256 * 1024 * 1024;

type SavePicker = (options: {
  suggestedName: string;
}) => Promise<FileSystemFileHandle>;

function save(blob: Blob, name: string) {
  const link = document.createElement("a");
  link.href = URL.createObjectURL(blob);
  link.download = name;
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 60_000);
}

async function digest(blob: Blob) {
  const hash = await crypto.subtle.digest("SHA-256", await blob.arrayBuffer());
  return [...new Uint8Array(hash)]
    .map((byte) => byte.toString(16).padStart(2, "0"))
    .join("");
}

export function FileView({
  session,
  write,
  c,
  language,
  perform,
  confirm,
  onStop,
}: {
  session: ToolsSession;
  write: boolean;
  c: ToolsCopy;
  language: Language;
  perform: Perform;
  confirm: Confirm;
  onStop: () => void;
}) {
  const [listing, setListing] = useState<Listing | null>(null);
  const [path, setPath] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [progress, setProgress] = useState<string | null>(null);
  const [naming, setNaming] = useState<{
    from: Entry | null;
    to: string;
  } | null>(null);
  const picker = useRef<HTMLInputElement>(null);
  const show = useCallback(
    async (target: string | null) => {
      setBusy(true);
      setError(null);
      try {
        const listing = await session.list(target);
        setListing(listing);
        setPath(listing.path);
        setNaming(null);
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
    void show(null);
  }, [show]);
  const folder = listing?.path ?? "";
  const work = async (
    text: string,
    job: (signal: AbortSignal) => Promise<unknown>,
    changed = true,
  ) => {
    setBusy(true);
    const done = await perform(text, job);
    setProgress(null);
    setBusy(false);
    if (done && changed) await show(folder);
    return done;
  };
  const report = (name: string) => (done: number, size: number) =>
    setProgress(c.progress(name, bytes(done, language), bytes(size, language)));

  const download = async (entry: Entry) => {
    const source = joined(folder, entry.name);
    const pick = (window as { showSaveFilePicker?: SavePicker })
      .showSaveFilePicker;
    const text = `${c.download}: ${source}`;
    if (entry.size <= MEMORY_LIMIT || !pick) {
      await work(
        text,
        async (signal) => {
          if (entry.size > MEMORY_LIMIT) throw new Error(c.tooLargeHere);
          const parts: Uint8Array<ArrayBuffer>[] = [];
          const sink = {
            write: async (part: Uint8Array) => {
              parts.push(new Uint8Array(part));
            },
          };
          const sent = await session.download(
            source,
            sink,
            report(entry.name),
            signal,
          );
          const blob = new Blob(parts);
          if ((await digest(blob)) !== sent.sha256) throw new Error(c.damaged);
          save(blob, entry.name);
        },
        false,
      );
      return;
    }
    let handle: FileSystemFileHandle;
    try {
      handle = await pick({ suggestedName: entry.name });
    } catch {
      return;
    }
    await work(
      text,
      async (signal) => {
        const file = await handle.createWritable();
        try {
          await session.download(
            source,
            { write: (part) => file.write(new Uint8Array(part)) },
            report(entry.name),
            signal,
          );
          await file.close();
        } catch (failure) {
          // The browser's own unfinished copy.
          await file.abort().catch(() => {});
          throw failure;
        }
      },
      false,
    );
  };
  const upload = async (file: File) => {
    const taken = listing?.entries.some(
      (entry) => entry.name.toLowerCase() === file.name.toLowerCase(),
    );
    if (taken && !(await confirm(c.confirm.overwrite(file.name)))) return;
    await work(`${c.upload}: ${joined(folder, file.name)}`, (signal) =>
      session.upload(
        file,
        { folder, name: file.name, overwrite: !!taken },
        (done) => report(file.name)(done, file.size),
        signal,
      ),
    );
  };
  const remove = async (entry: Entry) => {
    const target = joined(folder, entry.name);
    const recursive = entry.kind === "folder";
    if (
      await confirm(
        recursive ? c.confirm.folder(target) : c.confirm.file(target),
      )
    )
      await work(`${c.remove}: ${target}`, () =>
        session.change({ type: "remove", path: target, recursive }),
      );
  };
  const rename = async (event: FormEvent) => {
    event.preventDefault();
    const name = naming?.to.trim();
    if (!naming || !name) return;
    const from = naming.from;
    if (from)
      await work(`${c.rename}: ${joined(folder, from.name)} → ${name}`, () =>
        session.change({
          type: "rename",
          path: joined(folder, from.name),
          name,
        }),
      );
    else
      await work(`${c.newFolder}: ${joined(folder, name)}`, () =>
        session.change({ type: "make_folder", path: joined(folder, name) }),
      );
  };
  return (
    <>
      <form
        className="tools-path"
        onSubmit={(event) => {
          event.preventDefault();
          void show(path.trim() || null);
        }}
      >
        <label className="field">
          <span>{c.path}</span>
          <input
            autoComplete="off"
            spellCheck={false}
            value={path}
            placeholder={c.volumes}
            onChange={(event) => setPath(event.target.value)}
          />
        </label>
        <button type="submit" className="button" disabled={busy}>
          {c.go}
        </button>
        <button
          type="button"
          className="button"
          disabled={busy || folder === ""}
          onClick={() => void show(listing?.parent ?? null)}
        >
          {c.up}
        </button>
        <button
          type="button"
          className="button"
          disabled={busy}
          onClick={() => void show(folder || null)}
        >
          {c.refresh}
        </button>
        {write && folder !== "" && (
          <>
            <button
              type="button"
              className="button"
              disabled={busy}
              onClick={() => setNaming({ from: null, to: "" })}
            >
              {c.newFolder}
            </button>
            <button
              type="button"
              className="button"
              disabled={busy}
              onClick={() => picker.current?.click()}
            >
              {c.upload}
            </button>
            <input
              ref={picker}
              type="file"
              hidden
              onChange={(event) => {
                const file = event.target.files?.[0];
                event.target.value = "";
                if (file) void upload(file);
              }}
            />
          </>
        )}
      </form>
      {error && (
        <p role="alert" className="form-error">
          {error}
        </p>
      )}
      {progress && (
        <p role="status" className="notice">
          {progress}{" "}
          <button type="button" className="button" onClick={onStop}>
            {c.stop}
          </button>
        </p>
      )}
      {naming && (
        <form className="tools-path" onSubmit={(event) => void rename(event)}>
          <label className="field">
            <span>
              {naming.from ? `${c.newName}: ${naming.from.name}` : c.newFolder}
            </span>
            <input
              // biome-ignore lint/a11y/noAutofocus: opened by the operator's own click
              autoFocus
              required
              maxLength={255}
              value={naming.to}
              onChange={(event) =>
                setNaming({ ...naming, to: event.target.value })
              }
            />
          </label>
          <button type="submit" className="button primary" disabled={busy}>
            {c.save}
          </button>
          <button
            type="button"
            className="button"
            onClick={() => setNaming(null)}
          >
            {c.cancel}
          </button>
        </form>
      )}
      {listing?.truncated && <p className="notice">{c.truncated}</p>}
      {listing?.entries.length === 0 && <p className="muted">{c.empty}</p>}
      {listing && listing.entries.length > 0 && (
        <div className="table-scroll">
          <table className="device-table tools-table">
            <thead>
              <tr>
                <th scope="col">{c.name}</th>
                <th scope="col">{c.size}</th>
                <th scope="col">{c.modified}</th>
                <th scope="col">
                  <span className="sr-only">{c.actions}</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {listing.entries.map((entry) => (
                <tr key={entry.name}>
                  <td>
                    {entry.kind === "folder" ? (
                      <button
                        type="button"
                        className="inline-link"
                        disabled={busy}
                        onClick={() => void show(joined(folder, entry.name))}
                      >
                        {entry.name}
                      </button>
                    ) : (
                      entry.name
                    )}{" "}
                    {entry.kind !== "file" && folder !== "" && (
                      <small className="muted">{c.kinds[entry.kind]}</small>
                    )}
                  </td>
                  <td>{entry.size > 0 && bytes(entry.size, language)}</td>
                  <td>
                    {entry.modified > 0 && moment(entry.modified, language)}
                  </td>
                  <td>
                    {entry.kind === "file" && (
                      <button
                        type="button"
                        className="button"
                        disabled={busy}
                        aria-label={`${c.download}: ${entry.name}`}
                        onClick={() => void download(entry)}
                      >
                        {c.download}
                      </button>
                    )}
                    {write && folder !== "" && (
                      <>
                        <button
                          type="button"
                          className="button"
                          disabled={busy}
                          aria-label={`${c.rename}: ${entry.name}`}
                          onClick={() =>
                            setNaming({ from: entry, to: entry.name })
                          }
                        >
                          {c.rename}
                        </button>
                        <button
                          type="button"
                          className="button"
                          disabled={busy}
                          aria-label={`${c.remove}: ${entry.name}`}
                          onClick={() => void remove(entry)}
                        >
                          {c.remove}
                        </button>
                      </>
                    )}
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
