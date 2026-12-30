/** The browser's side of one terminal: control messages are text, what is typed and printed is binary. */

export type Choice = { shell: string; run_as: string; identity: string };
export type Notice =
  | { type: "choices"; choices: Choice[] }
  | { type: "opened" }
  | { type: "ended"; reason: string; exit_code: number | null };
export type TerminalView = {
  id: string;
  operator: string | null;
  shell: string;
  run_as: string;
  identity: string;
  ending: string | null;
  exit_code: number | null;
  opened_at: number;
  ended_at: number | null;
};

/** Well below the server's message limit. */
const PIECE = 32 * 1024;

export function pieces(data: Uint8Array): Uint8Array[] {
  const parts: Uint8Array[] = [];
  for (let at = 0; at < data.length; at += PIECE)
    parts.push(data.subarray(at, at + PIECE));
  return parts;
}

export function parseNotice(text: string): Notice | null {
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch {
    return null;
  }
  if (typeof value !== "object" || value === null || !("type" in value))
    return null;
  if (value.type === "choices" && "choices" in value)
    return Array.isArray(value.choices) ? (value as Notice) : null;
  if (value.type === "opened") return { type: "opened" };
  if (value.type === "ended" && "reason" in value)
    return typeof value.reason === "string" ? (value as Notice) : null;
  return null;
}

/** The accounts a shell can run as, and the shells, in the order the device offered them. */
export function shellsOf(choices: Choice[]) {
  return [...new Set(choices.map((choice) => choice.shell))];
}
export function accountsOf(choices: Choice[], shell: string) {
  return choices.filter((choice) => choice.shell === shell);
}

/** Whether the account may change anything on the device. */
export function powerful(choice: Choice, platform: "windows" | "linux") {
  return (
    choice.run_as === "root" ||
    (choice.run_as === "service" && platform === "windows")
  );
}

export type Terminal = {
  open: (choice: Choice, columns: number, rows: number) => void;
  type: (text: string) => void;
  /** A whole message of the tools. */
  send: (message: string | Uint8Array<ArrayBuffer>) => void;
  resize: (columns: number, rows: number) => void;
  /** The screen has shown this much more, so the device may send more. */
  taken: (bytes: number) => void;
  close: () => void;
};

export function connectTerminal(
  tenant: string,
  device: string,
  csrf: string,
  on: {
    notice: (notice: Notice) => void;
    output: (data: Uint8Array) => void;
    /** Messages of the tools that are no notices of the session. */
    text?: (text: string) => void;
  },
  channel: "terminal" | "tools" = "terminal",
): Terminal {
  const scheme = location.protocol === "https:" ? "wss:" : "ws:";
  const socket = new WebSocket(
    `${scheme}//${location.host}/api/tenants/${tenant}/devices/${device}/${channel}`,
  );
  socket.binaryType = "arraybuffer";
  const encoder = new TextEncoder();
  let ended = false;
  const say = (value: unknown) => {
    if (socket.readyState === WebSocket.OPEN)
      socket.send(JSON.stringify(value));
  };
  const end = (notice: Notice) => {
    if (ended) return;
    ended = true;
    on.notice(notice);
  };
  socket.onopen = () => say({ csrf_token: csrf });
  socket.onmessage = (event) => {
    if (event.data instanceof ArrayBuffer) {
      if (!ended) on.output(new Uint8Array(event.data));
      return;
    }
    const notice = parseNotice(String(event.data));
    if (notice?.type === "ended") end(notice);
    else if (notice && !ended) on.notice(notice);
    else if (!ended) on.text?.(String(event.data));
  };
  socket.onclose = () =>
    end({ type: "ended", reason: "connection", exit_code: null });
  return {
    open: (choice, columns, rows) =>
      say({
        type: "open",
        shell: choice.shell,
        run_as: choice.run_as,
        columns,
        rows,
      }),
    type: (text) => {
      if (socket.readyState === WebSocket.OPEN)
        for (const part of pieces(encoder.encode(text)))
          socket.send(part as Uint8Array<ArrayBuffer>);
    },
    send: (message) => {
      if (socket.readyState === WebSocket.OPEN) socket.send(message);
    },
    resize: (columns, rows) => say({ type: "resize", columns, rows }),
    taken: (bytes) => say({ type: "taken", bytes }),
    close: () => {
      ended = true;
      socket.close();
    },
  };
}
