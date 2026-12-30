import assert from "node:assert/strict";
import { test } from "node:test";

import {
  CHUNK,
  joined,
  readData,
  readReply,
  scopeOf,
  ToolsClosed,
  ToolsError,
  ToolsSession,
  WINDOW,
} from "../src/tools/session.ts";

type Sent = string | Uint8Array;

function session(answer: (message: Sent, session: ToolsSession) => void) {
  const sent: Sent[] = [];
  const tools = new ToolsSession((message) => {
    sent.push(message);
    queueMicrotask(() => answer(message, tools));
  });
  return { tools, sent };
}
const never = new AbortController().signal;

test("a listing in parts becomes one, and a refusal an error", async () => {
  const { tools } = session((message, tools) => {
    const request = JSON.parse(message as string);
    const part = (name: string, last: boolean) =>
      tools.receive(
        JSON.stringify({
          type: "listing",
          id: request.id,
          path: "/a",
          parent: "/",
          entries: [{ name, kind: "file", size: 1, modified: 1 }],
          last,
          truncated: false,
        }),
      );
    if (request.type === "list") {
      part("x", false);
      part("y", true);
    } else
      tools.receive(
        JSON.stringify({ type: "failed", id: request.id, problem: "denied" }),
      );
  });
  const listing = await tools.list("/a");
  assert.deepEqual(
    listing.entries.map((entry) => entry.name),
    ["x", "y"],
  );
  await assert.rejects(
    tools.change({ type: "make_folder", path: "/a/b" }),
    (error) => error instanceof ToolsError && error.problem === "denied",
  );
});

test("an upload keeps within the window and ends with the digest", async () => {
  const content = new Uint8Array(WINDOW + 3 * CHUNK + 5).map((_, i) => i % 253);
  const stored: number[] = [];
  let ahead = 0;
  let most = 0;
  const { tools } = session((message, tools) => {
    if (typeof message === "string") {
      const request = JSON.parse(message);
      if (request.type === "upload")
        tools.receive(JSON.stringify({ type: "ready", id: request.id }));
      // The device works in order, so this comes after the data before it.
      if (request.type === "upload_end")
        setTimeout(() => {
          tools.receive(
            JSON.stringify({
              type: "stored",
              id: request.id,
              path: "/a/f",
              size: stored.length,
              sha256: "ab",
            }),
          );
        }, 1);
      return;
    }
    const bytes = message.subarray(13);
    ahead += bytes.length;
    most = Math.max(most, ahead);
    setTimeout(() => {
      ahead -= bytes.length;
      stored.push(...bytes);
      tools.receive(
        JSON.stringify({ type: "taken", id: 1, offset: stored.length }),
      );
    }, 1);
  });
  const reply = await tools.upload(
    new Blob([content]),
    { folder: "/a", name: "f", overwrite: false },
    () => {},
    never,
  );
  assert.equal(reply.size, content.length);
  assert.deepEqual(Uint8Array.from(stored), content);
  assert.ok(most <= WINDOW + CHUNK);
});

test("a download is acknowledged as it is stored, and can be stopped", async () => {
  const content = new Uint8Array(200_000).map((_, i) => i % 241);
  const send = (tools: ToolsSession, id: number, until: number) => {
    for (let at = 0; at < until; at += CHUNK) {
      const bytes = content.subarray(at, Math.min(at + CHUNK, until));
      const message = new Uint8Array(13 + bytes.length);
      const view = new DataView(message.buffer);
      view.setUint8(0, 2);
      view.setUint32(1, id, true);
      view.setBigUint64(5, BigInt(at), true);
      message.set(bytes, 13);
      tools.receive(message.buffer);
    }
  };
  const device = (whole: boolean) =>
    session((message, tools) => {
      const request = JSON.parse(message as string);
      if (request.type !== "download") return;
      const { id } = request;
      const size = content.length;
      tools.receive(JSON.stringify({ type: "sending", id, name: "f", size }));
      setTimeout(() => {
        send(tools, id, whole ? size : CHUNK);
        if (whole)
          tools.receive(
            JSON.stringify({ type: "sent", id, size, sha256: "cd" }),
          );
      }, 1);
    });
  const parts: number[] = [];
  const sink = {
    write: async (bytes: Uint8Array) => {
      parts.push(...bytes);
    },
  };
  const whole = device(true);
  await whole.tools.download("/a/f", sink, () => {}, never);
  assert.deepEqual(Uint8Array.from(parts), content);
  assert.ok(
    whole.sent.some((m) => typeof m === "string" && m.includes('"ack"')),
  );

  const stop = new AbortController();
  const half = device(false);
  setTimeout(() => stop.abort(), 20);
  await assert.rejects(
    half.tools.download("/a/f", sink, () => {}, stop.signal),
    {
      name: "AbortError",
    },
  );
  assert.ok(
    half.sent.some((m) => typeof m === "string" && m.includes('"cancel"')),
  );
});

test("the end of the session ends what waits", async () => {
  const { tools } = session(() => {});
  const waiting = tools.processes();
  tools.close();
  await assert.rejects(waiting, ToolsClosed);
  await assert.rejects(tools.services(), ToolsClosed);
});

test("paths, scopes and foreign messages", () => {
  assert.equal(joined("C:\\", "a"), "C:\\a");
  assert.equal(joined("C:\\x", "a"), "C:\\x\\a");
  assert.equal(joined("/", "a"), "/a");
  assert.equal(joined("", "D:\\"), "D:\\");
  assert.deepEqual(scopeOf("tools.rs"), {
    read: true,
    write: false,
    system: true,
  });
  assert.equal(scopeOf("bash").read, false);
  assert.equal(readReply("[]"), null);
  assert.equal(readData(new ArrayBuffer(5)), null);
});
