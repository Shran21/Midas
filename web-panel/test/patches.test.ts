import assert from "node:assert/strict";
import { test } from "node:test";

import {
  type Approval,
  approvalsOf,
  hex,
  size,
  unattended,
} from "../src/patches/model.ts";

test("an approval covers one exact revision", () => {
  const approval = { update_id: "u", revision: 1 } as Approval;
  assert.equal(
    approvalsOf({ update_id: "u", revision: 1 }, [approval]).length,
    1,
  );
  assert.equal(
    approvalsOf({ update_id: "u", revision: 2 }, [approval]).length,
    0,
  );
});

test("errors and sizes read as Windows shows them", () => {
  assert.equal(hex(-2145124329), "0x80240017");
  assert.equal(hex(0), "0x00000000");
  assert.equal(size(0, "en"), null);
  assert.equal(size(1_048_576 * 350, "en"), "350 MB");
  assert.equal(size(1_048_576 * 1536, "hu"), "1,5 GB");
});

test("consent and questions rule out an unattended installation", () => {
  assert.equal(unattended({ terms: false, interactive: false }), true);
  assert.equal(unattended({ terms: true, interactive: false }), false);
  assert.equal(unattended({ terms: false, interactive: true }), false);
});
