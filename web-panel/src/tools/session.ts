/**
 * The browser's side of a session with a device's files, processes and services. Requests and
 * answers are JSON with a common `id`; file data is binary `[kind][id LE][offset LE][bytes]`.
 */

export const CHUNK = 16 * 1024;
/** Bytes a sender may have ahead of what the other side has stored. */
export const WINDOW = 512 * 1024;
const ACK_STEP = 128 * 1024;
const HEADER = 13;

export type Problem =
  | "denied"
  | "not_granted"
  | "not_found"
  | "exists"
  | "not_empty"
  | "no_space"
  | "too_large"
  | "in_use"
  | "invalid"
  | "protected"
  | "unavailable";
export type Entry = {
  name: string;
  kind: "folder" | "file" | "link" | "other";
  size: number;
  modified: number;
};
export type Listing = {
  path: string;
  parent: string | null;
  entries: Entry[];
  truncated: boolean;
};
export type Process = {
  pid: number;
  name: string;
  user: string | null;
  memory: number;
  cpu_seconds: number;
  started: number;
};
export type Service = {
  name: string;
  label: string;
  state: string;
  automatic: boolean;
};
export type ServiceAction = "start" | "stop" | "restart";

export type Request =
  | { type: "list"; path: string | null }
  | { type: "download"; path: string }
  | {
      type: "upload";
      folder: string;
      name: string;
      size: number;
      overwrite: boolean;
    }
  | { type: "make_folder"; path: string }
  | { type: "rename"; path: string; name: string }
  | { type: "remove"; path: string; recursive: boolean }
  | { type: "processes" }
  | { type: "end_process"; pid: number; started: number }
  | { type: "services" }
  | { type: "service"; name: string; action: ServiceAction };

type Reply = { type: string; id: number } & Record<string, unknown>;

/** What the device could not do. */
export class ToolsError extends Error {
  problem: Problem;
  constructor(problem: Problem) {
    super(problem);
    this.problem = problem;
  }
}

/** The session is over; what was under way may or may not have been done. */
export class ToolsClosed extends Error {}

export function dataMessage(id: number, offset: number, bytes: Uint8Array) {
  const message = new Uint8Array(HEADER + bytes.length);
  const view = new DataView(message.buffer);
  view.setUint8(0, 1);
  view.setUint32(1, id, true);
  view.setBigUint64(5, BigInt(offset), true);
  message.set(bytes, HEADER);
  return message;
}

export function readData(buffer: ArrayBuffer) {
  if (buffer.byteLength <= HEADER || buffer.byteLength > HEADER + CHUNK)
    return null;
  const view = new DataView(buffer);
  if (view.getUint8(0) !== 2) return null;
  return {
    id: view.getUint32(1, true),
    offset: Number(view.getBigUint64(5, true)),
    bytes: new Uint8Array(buffer, HEADER),
  };
}

export function readReply(text: string): Reply | null {
  try {
    const value: unknown = JSON.parse(text);
    return typeof value === "object" &&
      value !== null &&
      "type" in value &&
      typeof value.type === "string" &&
      "id" in value &&
      typeof value.id === "number"
      ? (value as Reply)
      : null;
  } catch {
    return null;
  }
}

/** The path of an entry of a folder; the list of volumes names them by their paths. */
export function joined(folder: string, name: string) {
  if (folder === "") return name;
  const separator = folder.includes("\\") ? "\\" : "/";
  return folder.endsWith(separator)
    ? `${folder}${name}`
    : `${folder}${separator}${name}`;
}

/** The scope a session was opened with, such as `tools.rw`. */
export function scopeOf(shell: string) {
  const letters = shell.startsWith("tools.") ? shell.slice(6) : "";
  return {
    read: letters.includes("r"),
    write: letters.includes("w"),
    system: letters.includes("s"),
  };
}

export type Sink = {
  write: (bytes: Uint8Array) => Promise<void>;
};
type Pending = {
  resolve: (reply: Reply) => void;
  reject: (error: Error) => void;
  items: unknown[];
  taken?: (offset: number) => void;
  data?: (offset: number, bytes: Uint8Array) => void;
};

export class ToolsSession {
  #send: (message: string | Uint8Array<ArrayBuffer>) => void;
  #next = 1;
  #pending = new Map<number, Pending>();
  #closed = false;

  constructor(send: (message: string | Uint8Array<ArrayBuffer>) => void) {
    this.#send = send;
  }

  #say(id: number, value: object) {
    this.#send(JSON.stringify({ ...value, id }));
  }

  #open(request: Request, extra: Partial<Pending> = {}) {
    if (this.#closed)
      return { id: 0, answer: Promise.reject(new ToolsClosed()) };
    const id = this.#next++;
    const answer = new Promise<Reply>((resolve, reject) => {
      this.#pending.set(id, { resolve, reject, items: [], ...extra });
    });
    this.#say(id, request);
    return { id, answer };
  }

  /** A message of the device, as it came through the socket. */
  receive(message: string | ArrayBuffer) {
    if (typeof message !== "string") {
      const data = readData(message);
      if (data) this.#pending.get(data.id)?.data?.(data.offset, data.bytes);
      return;
    }
    const reply = readReply(message);
    const pending = reply && this.#pending.get(reply.id);
    if (!reply || !pending) return;
    const list = {
      listing: "entries",
      processes: "processes",
      services: "services",
    }[reply.type];
    if (list) {
      pending.items.push(...(reply[list] as unknown[]));
      if (!reply.last) return;
      reply[list] = pending.items;
    } else if (reply.type === "taken") {
      pending.taken?.(reply.offset as number);
      return;
    } else if (reply.type === "ready" || reply.type === "sending") {
      const waiting = pending.resolve;
      waiting(reply);
      return;
    }
    this.#pending.delete(reply.id);
    if (reply.type === "failed")
      pending.reject(new ToolsError(reply.problem as Problem));
    else pending.resolve(reply);
  }

  /** The session is over: whatever still waits will not be answered. */
  close() {
    this.#closed = true;
    for (const pending of this.#pending.values())
      pending.reject(new ToolsClosed());
    this.#pending.clear();
  }

  async list(path: string | null): Promise<Listing> {
    return (await this.#open({ type: "list", path }).answer) as Reply & Listing;
  }
  async processes(): Promise<Process[]> {
    const reply = await this.#open({ type: "processes" }).answer;
    return reply.processes as Process[];
  }
  async services(): Promise<Service[]> {
    const reply = await this.#open({ type: "services" }).answer;
    return reply.services as Service[];
  }
  async change(
    request: Extract<
      Request,
      {
        type: "make_folder" | "rename" | "remove" | "end_process" | "service";
      }
    >,
  ) {
    await this.#open(request).answer;
  }

  /** Sends a file; the device keeps it only when it is complete. */
  async upload(
    file: Blob,
    target: { folder: string; name: string; overwrite: boolean },
    progress: (done: number) => void,
    signal: AbortSignal,
  ) {
    let taken = 0;
    let wake = () => {};
    const { id, answer } = this.#open(
      { type: "upload", size: file.size, ...target },
      {
        taken: (offset) => {
          taken = offset;
          progress(offset);
          wake();
        },
      },
    );
    await answer;
    // The final answer comes to a promise of its own.
    let failed: Error | null = null;
    const stored = new Promise<Reply>((resolve, reject) => {
      const pending = this.#pending.get(id);
      if (!pending) return reject(new ToolsClosed());
      pending.resolve = resolve;
      pending.reject = (error) => {
        failed = error;
        wake();
        reject(error);
      };
    });
    stored.catch(() => {});
    const stop = () => {
      this.#pending.delete(id);
      failed = new DOMException("", "AbortError");
      if (!this.#closed) this.#say(id, { type: "cancel" });
      wake();
    };
    signal.addEventListener("abort", stop, { once: true });
    try {
      for (let sent = 0; sent < file.size; ) {
        while (sent - taken >= WINDOW && !failed)
          await new Promise<void>((resolve) => {
            wake = resolve;
          });
        if (failed) throw failed;
        const part = await file.slice(sent, sent + CHUNK).arrayBuffer();
        if (failed) throw failed;
        this.#send(dataMessage(id, sent, new Uint8Array(part)));
        sent += part.byteLength;
      }
      if (failed) throw failed;
      this.#say(id, { type: "upload_end" });
      return (await stored) as Reply & {
        path: string;
        size: number;
        sha256: string;
      };
    } finally {
      signal.removeEventListener("abort", stop);
    }
  }

  /** Receives a file into the sink, no faster than the sink stores it. */
  async download(
    path: string,
    sink: Sink,
    progress: (done: number, size: number) => void,
    signal: AbortSignal,
  ) {
    let received = 0;
    let acked = 0;
    let size = 0;
    let writing: Promise<void> = Promise.resolve();
    let fail: (error: Error) => void = () => {};
    const { id, answer } = this.#open(
      { type: "download", path },
      {
        data: (offset, bytes) => {
          if (offset !== received) return fail(new ToolsError("invalid"));
          received += bytes.length;
          const until = received;
          writing = writing
            .then(() => sink.write(bytes))
            .then(() => {
              progress(until, size);
              if (until - acked >= ACK_STEP && !this.#closed) {
                acked = until;
                this.#say(id, { type: "ack", offset: until });
              }
            });
          writing.catch((error) => fail(error));
        },
      },
    );
    size = (await answer).size as number;
    const sent = new Promise<Reply>((resolve, reject) => {
      const pending = this.#pending.get(id);
      fail = (error) => {
        this.#pending.delete(id);
        if (!this.#closed) this.#say(id, { type: "cancel" });
        reject(error);
      };
      if (!pending) return reject(new ToolsClosed());
      pending.resolve = resolve;
      pending.reject = reject;
    });
    const stop = () => fail(new DOMException("", "AbortError"));
    signal.addEventListener("abort", stop, { once: true });
    try {
      const reply = (await sent) as Reply & { size: number; sha256: string };
      await writing;
      if (received !== reply.size) throw new ToolsError("invalid");
      return reply;
    } finally {
      signal.removeEventListener("abort", stop);
    }
  }
}
