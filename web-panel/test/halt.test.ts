import assert from "node:assert/strict";
import { test } from "node:test";

import { haltCopy } from "../src/halt/copy.ts";
import { endedList, validReason } from "../src/halt/model.ts";
import { restartCopy } from "../src/maintenance/restartCopy.ts";
import { patchCopy } from "../src/patches/copy.ts";
import { scriptCopy } from "../src/scripts/copy.ts";

test("a stop needs a reason a person can read", () => {
  for (const text of ["", "  ", "ab", "x".repeat(501)])
    assert.equal(validReason(text), false, text.slice(0, 5));
  for (const text of ["Gyanús belépés", " abc ", "x".repeat(500)])
    assert.equal(validReason(text), true, text.slice(0, 5));
});

test("only what really ended is listed", () => {
  const ended = { remote: 2, terminals: 0, scripts: 1, restarts: 0, joins: 0 };
  assert.equal(endedList(ended, haltCopy.hu.counts), "2 távsegítés, 1 szkript");
  assert.equal(
    endedList({ ...ended, remote: 0, scripts: 0 }, haltCopy.en.counts),
    "",
  );
});

test("everything that waits can say that a stop holds it back", () => {
  const waiting = { status: "waiting", reason: "halted" } as const;
  for (const language of ["hu", "en"] as const)
    for (const text of [
      scriptCopy[language].status({ ...waiting, exit_code: null }),
      patchCopy[language].status(waiting),
      restartCopy[language].status(waiting),
    ])
      assert.match(text, /vészleállítás van érvényben|emergency stop is in/);
});
