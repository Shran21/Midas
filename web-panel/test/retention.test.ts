import assert from "node:assert/strict";
import { test } from "node:test";

import { auditCopy } from "../src/audit/copy.ts";
import { limitsOf, parseDays } from "../src/retention/model.ts";
import { scriptCopy } from "../src/scripts/copy.ts";

test("a customer sees its own times, or the default ones", () => {
  const setting = { minimum: 1, maximum: 3650, default: 30 };
  const limits = limitsOf({
    settings: [
      { key: "retention.output_days", ...setting },
      { key: "retention.history_days", ...setting, minimum: 30, default: 365 },
      { key: "agent.ring", ...setting },
    ],
    values: [
      {
        level: "tenant",
        scope_id: "x",
        key: "retention.output_days",
        value: 7,
      },
    ],
  });
  assert.deepEqual(
    limits.map((limit) => limit.value),
    [7, 365],
  );
  const [, history] = limits;
  assert.ok(history);
  for (const text of ["", "x", "29", "3651", "1e3", "-40", "40.5"])
    assert.equal(parseDays(text, history), null, text);
  assert.equal(parseDays(" 90 ", history), 90);
});

test("removed output is told apart from no output", () => {
  for (const language of ["hu", "en"] as const) {
    assert.notEqual(
      scriptCopy[language].outputRemoved,
      scriptCopy[language].noOutput,
    );
    assert.match(JSON.stringify(auditCopy[language]), /"tenant.delete":/);
  }
});
