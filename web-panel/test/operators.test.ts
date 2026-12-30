import assert from "node:assert/strict";
import { test } from "node:test";

import { auditCopy } from "../src/audit/copy.ts";
import { operatorCopy } from "../src/operators/copy.ts";
import { type Account, changed, steps } from "../src/operators/model.ts";

const account: Account = {
  id: "a",
  login: "a",
  display_name: "Anna",
  enabled: true,
  platform_admin: false,
  passkeys: 1,
  directory: false,
};

test("nobody is offered anything about their own account", () => {
  assert.deepEqual(steps(account, "a"), []);
  assert.deepEqual(steps(account, "b"), ["recover", "promote", "disable"]);
  assert.deepEqual(
    steps({ ...account, platform_admin: true }, "b")[1],
    "demote",
  );
  assert.deepEqual(steps({ ...account, enabled: false }, "b"), ["enable"]);
  assert.ok(!steps({ ...account, directory: true }, "b").includes("recover"));
});

test("disabling takes the administration too, and enabling does not give it back", () => {
  const admin = { ...account, platform_admin: true };
  const off = changed(admin, "disable");
  assert.deepEqual(off, { enabled: false, platform_admin: false });
  assert.deepEqual(changed({ ...account, ...off }, "enable"), {
    enabled: true,
    platform_admin: false,
  });
});

test("every step is explained in both languages", () => {
  for (const language of ["hu", "en"] as const) {
    const texts = JSON.stringify(auditCopy[language]);
    for (const action of ["access.operator_set", "access.operator_recovery"])
      assert.ok(texts.includes(`"${action}":`), action);
    for (const step of [
      "disable",
      "enable",
      "promote",
      "demote",
      "recover",
    ] as const) {
      const question = operatorCopy[language].ask(step, account);
      assert.match(question.title, /Anna/);
      assert.ok(question.text.length > 30);
    }
  }
});
