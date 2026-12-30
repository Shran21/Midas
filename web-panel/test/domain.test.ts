import assert from "node:assert/strict";
import { test } from "node:test";

import { domainCopy } from "../src/domain/copy.ts";
import {
  type JoinPlan,
  lines,
  open,
  startable,
  suggestedName,
  takesOver,
  unitLabel,
  validName,
} from "../src/domain/model.ts";

test("computer names follow the server's rule", () => {
  for (const name of ["PC-01", "a", "SRV2026-DC-0001"])
    assert.equal(validName(name), true, name);
  for (const name of ["", "-pc", "pc-", "12345", "pc_1", "pc 1", "árvíz"])
    assert.equal(validName(name), false, name);
  assert.equal(validName("SRV2026-DC-00012"), false);
  assert.equal(suggestedName("Anna gépe"), "");
});

test("units read from the top down", () => {
  assert.equal(
    unitLabel("OU=Laptops,OU=Workstations,DC=corp,DC=example"),
    "Workstations / Laptops",
  );
  assert.equal(unitLabel("DC=corp,DC=example"), "DC=corp,DC=example");
  assert.deepEqual(lines(" OU=A \n\nOU=B\n"), ["OU=A", "OU=B"]);
});

test("both languages explain the same findings", () => {
  const codes = (language: "hu" | "en") =>
    Object.entries(domainCopy[language].items).map(([id, item]) => [
      id,
      Object.keys(item.codes),
    ]);
  assert.deepEqual(codes("hu"), codes("en"));
});

test("a join starts only from a recent check without an obstacle", () => {
  const check = {
    id: "1",
    customer: "",
    device: "",
    operator: null,
    domain: "corp.example",
    unit: "OU=A,DC=corp,DC=example",
    name: "PC-01",
    current_name: "PC-01",
    ready: true,
    items: [],
    created_at: 1000,
  };
  const plan: JoinPlan = {
    domain: "corp.example",
    connector: "",
    bases: [],
    target_ready: true,
    connector_ready: true,
    connector_creates: true,
    last: check,
    join: null,
  };
  assert.equal(startable(plan, 1100), true);
  assert.equal(startable(plan, 1900), false);
  assert.equal(startable({ ...plan, connector_creates: false }, 1100), false);
  const refused = { ...check, ready: false };
  assert.equal(startable({ ...plan, last: refused }, 1100), false);
  const join = {
    id: "2",
    operator: "",
    connector: "",
    domain: "",
    unit: "",
    name: "",
    reason: null,
    error: null,
    created_at: 1,
    kept_until: null,
    returned_at: null,
    finished_at: null,
  };
  for (const status of [
    "requested",
    "delivered",
    "applied",
    "uncertain",
  ] as const) {
    assert.equal(open({ ...join, status }), true);
    assert.equal(
      startable({ ...plan, join: { ...join, status } }, 1100),
      false,
    );
  }
  assert.equal(open({ ...join, status: "expired" }), false);
  assert.equal(open({ ...join, status: "joined" }), false);
  const item = { id: "account", state: "warning" as const, detail: "" };
  assert.equal(
    takesOver({ ...check, items: [{ ...item, code: "exists" }] }),
    true,
  );
  assert.equal(
    takesOver({ ...check, items: [{ ...item, code: "none" }] }),
    false,
  );
});

test("every state and reason of a join has a text in both languages", () => {
  const keys = (value: object) => Object.keys(value).sort();
  for (const part of ["statuses", "reasons", "errors"] as const)
    assert.deepEqual(keys(domainCopy.hu[part]), keys(domainCopy.en[part]));
});
