import assert from "node:assert/strict";
import { test } from "node:test";

import { alertTitle } from "../src/devices/labels.ts";
import { scriptCopy } from "../src/scripts/copy.ts";
import { ANSWERED, remediationCopy } from "../src/scripts/remediation.ts";

test("every alert a rule can answer has a readable name", () => {
  for (const language of ["hu", "en"] as const)
    for (const kind of ANSWERED)
      assert.doesNotMatch(alertTitle(kind, language), /health\./);
  assert.ok(!(ANSWERED as readonly string[]).includes("device.offline"));
});

test("a withdrawn answer does not read as a stopped script", () => {
  const run = { status: "cancelled", reason: "resolved", exit_code: null };
  assert.match(
    scriptCopy.hu.status(run as Parameters<typeof scriptCopy.hu.status>[0]),
    /Visszavonva/,
  );
  assert.match(remediationCopy.en.used(0, 0), /has not run/);
  assert.match(remediationCopy.en.used(1, 1), /^1 run in/);
});
