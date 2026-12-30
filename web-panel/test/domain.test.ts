import assert from "node:assert/strict";
import { test } from "node:test";

import { domainCopy } from "../src/domain/copy.ts";
import {
  lines,
  suggestedName,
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
