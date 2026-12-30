import assert from "node:assert/strict";
import { test } from "node:test";

import {
  accountsOf,
  parseNotice,
  pieces,
  powerful,
  shellsOf,
} from "../src/terminal/connection.ts";
import { terminalCopy } from "../src/terminal/copy.ts";

const choices = [
  { shell: "powershell51", run_as: "service", identity: "SYSTEM" },
  { shell: "powershell51", run_as: "user", identity: "PC\\Anna" },
  { shell: "cmd", run_as: "service", identity: "SYSTEM" },
];

test("a long paste is split without losing anything", () => {
  const data = new Uint8Array(70_000).map((_, index) => index % 251);
  const parts = pieces(data);
  assert.equal(parts.length, 3);
  assert.deepEqual(Buffer.concat(parts), Buffer.from(data));
  assert.deepEqual(pieces(new Uint8Array()), []);
});

test("only the known messages of the server are understood", () => {
  assert.deepEqual(parseNotice('{"type":"opened"}'), { type: "opened" });
  assert.equal(
    parseNotice('{"type":"ended","reason":"idle","exit_code":null}')?.type,
    "ended",
  );
  for (const text of [
    "",
    "null",
    "[]",
    '{"type":"other"}',
    '{"type":"choices"}',
  ])
    assert.equal(parseNotice(text), null);
});

test("shells and accounts follow what the device offers", () => {
  assert.deepEqual(shellsOf(choices), ["powershell51", "cmd"]);
  assert.equal(accountsOf(choices, "powershell51").length, 2);
  assert.equal(powerful(choices[0], "windows"), true);
  assert.equal(powerful(choices[1], "windows"), false);
  assert.equal(powerful(choices[0], "linux"), false);
});

test("every ending has a text in both languages", () => {
  for (const copy of Object.values(terminalCopy)) {
    const unknown = copy.ended("something_new");
    for (const reason of [
      "closed",
      "idle",
      "timed_out",
      "connection",
      "offline",
      "busy",
      "denied",
      "signed_out",
      "stopped",
      "changed",
      "nothing_to_open",
      "no_answer",
      "failed",
      "server",
    ])
      assert.notEqual(copy.ended(reason), unknown, reason);
  }
});
