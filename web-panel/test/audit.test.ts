import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

import { auditCopy } from "../src/audit/copy.ts";
import {
  type AuditState,
  auditQuery,
  emptyFilter,
  pairs,
  verdict,
} from "../src/audit/model.ts";

test("every action the server records has a name in both languages", () => {
  const source = readFileSync(
    new URL("../../server/src/audit.rs", import.meta.url),
    "utf8",
  );
  const block = source.slice(
    source.indexOf("names!(Action {"),
    source.indexOf("names!(Outcome {"),
  );
  const actions = [...block.matchAll(/=> "([^"]+)"/g)]
    .map((match) => match[1])
    .sort();
  assert.ok(actions.length > 70);
  for (const language of ["hu", "en"] as const)
    assert.deepEqual(Object.keys(auditCopy[language].actions).sort(), actions);
});

test("a filter covers whole days", () => {
  assert.deepEqual(auditQuery(emptyFilter, null), { limit: 50 });
  const query = auditQuery(
    {
      action: "auth.sign_in",
      outcome: "denied",
      from: "2026-12-30",
      to: "2026-12-30",
    },
    77,
  );
  assert.equal(query.action, "auth.sign_in");
  assert.equal(query.outcome, "denied");
  assert.equal(query.before, 77);
  assert.equal((query.until ?? 0) - (query.since ?? 0), 86_400);
});

test("only an outside copy makes the log covered", () => {
  const state: AuditState = {
    length: 10,
    first_invalid: null,
    checkpoint: { number: 1, created_at: 1, length: 8, matches: true },
    copies: [],
  };
  assert.equal(verdict(state), "local");
  const copy = {
    sink: "folder" as const,
    number: 1,
    delivered_at: 1,
    waiting: 0,
    error: null,
  };
  assert.equal(verdict({ ...state, copies: [copy] }), "covered");
  assert.equal(
    verdict({ ...state, copies: [copy, { ...copy, waiting: 2 }] }),
    "late",
  );
  assert.equal(
    verdict({
      ...state,
      copies: [copy],
      checkpoint: { number: 1, created_at: 1, length: 8, matches: false },
    }),
    "contradicted",
  );
  assert.equal(verdict({ ...state, first_invalid: 3 }), "broken");
});

test("details read as pairs", () => {
  assert.deepEqual(
    pairs(
      {
        mode: "normal",
        uac: false,
        scope: { kind: "device", id: "x" },
        names: ["a", "b"],
        nothing: null,
        empty: [],
      },
      "igen",
      "nem",
    ),
    [
      ["mode", "normal"],
      ["uac", "nem"],
      ["scope.kind", "device"],
      ["scope.id", "x"],
      ["names", "a, b"],
    ],
  );
});
