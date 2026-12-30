import assert from "node:assert/strict";
import { test } from "node:test";

import { auditCopy } from "../src/audit/copy.ts";
import { backupCopy } from "../src/backup/copy.ts";
import { type Backup, troubles } from "../src/backup/model.ts";
import { domainCopy } from "../src/domain/copy.ts";
import { restartCopy } from "../src/maintenance/restartCopy.ts";
import { patchCopy } from "../src/patches/copy.ts";
import { scriptCopy } from "../src/scripts/copy.ts";

const good: Backup = {
  configured_at: 1,
  attempted_at: 2,
  succeeded_at: 2,
  bytes: 1024,
  error: null,
  overdue: false,
  notes_owed: 0,
  notes_error: null,
};

test("only trouble is announced, the most pressing first", () => {
  assert.deepEqual(troubles(good), []);
  assert.deepEqual(
    troubles({ ...good, error: "disk full", overdue: true, notes_owed: 2 }),
    ["failed", "overdue", "notes"],
  );
  // A folder nobody can write into matters before the first revocation.
  assert.deepEqual(troubles({ ...good, notes_error: "denied" }), ["notes"]);
});

test("every reason has words in both languages", () => {
  for (const language of ["hu", "en"] as const) {
    const { reasons } = backupCopy[language];
    for (const reason of [
      "missing_folder",
      "denied",
      "timeout",
      "write",
      "waiting",
    ])
      assert.ok(reasons[reason], `${language} ${reason}`);
    const restored = { status: "cancelled", reason: "restored" } as const;
    const words = [
      scriptCopy[language].status({ ...restored, exit_code: null }),
      patchCopy[language].status(restored),
      restartCopy[language].status(restored),
      JSON.stringify(domainCopy[language]),
    ];
    for (const text of words)
      assert.match(text, /visszaállításakor|was restored/);
    assert.match(JSON.stringify(auditCopy[language]), /"server.restore":/);
  }
});
