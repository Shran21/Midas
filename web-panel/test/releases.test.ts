import assert from "node:assert/strict";
import { test } from "node:test";

import { auditCopy } from "../src/audit/copy.ts";
import { releaseCopy } from "../src/releases/copy.ts";
import { matchFiles, nextStage, type Stage } from "../src/releases/model.ts";

const packages = [
  { platform: "windows-x64-msi", name: "agent.msi", size: 10, sha256: "ab" },
  { platform: "linux-x64-deb", name: "agent.deb", size: 20, sha256: "cd" },
];
const description = JSON.stringify({
  release: JSON.stringify({ version: "1.2.3", packages }),
  signature: "c2ln",
});
const file = (name: string, size: number) => ({ name, size });

test("the chosen files have to be the ones the release names", () => {
  const msi = file("agent.msi", 10);
  const deb = file("agent.deb", 20);
  const good = matchFiles(description, [deb, file("x.release", 1), msi]);
  assert.ok(typeof good === "object" && "files" in good);
  assert.equal(good.version, "1.2.3");
  assert.deepEqual(good.files, [
    { platform: "windows-x64-msi", file: msi },
    { platform: "linux-x64-deb", file: deb },
  ]);
  assert.deepEqual(matchFiles(description, [msi]), { missing: "agent.deb" });
  assert.deepEqual(matchFiles(description, [msi, file("agent.deb", 21)]), {
    missing: "agent.deb",
  });
  for (const broken of ["", "{}", '{"release":"x","signature":"y"}', "null"])
    assert.equal(matchFiles(broken, [msi, deb]), "description", broken);
});

test("a release goes one step at a time and never comes back", () => {
  const steps: Stage[] = ["ready"];
  for (let next = nextStage("ready"); next; next = nextStage(next))
    steps.push(next);
  assert.deepEqual(steps, ["ready", "test", "pilot", "all"]);
  assert.equal(nextStage("stopped"), null);
  assert.equal(nextStage("uploading"), null);
  for (const language of ["hu", "en"] as const) {
    for (const stage of steps.slice(1))
      assert.ok(releaseCopy[language].go[stage]);
    for (const action of [
      "agent.release_add",
      "agent.release_stage",
      "agent.update_offer",
      "agent.update_end",
    ])
      assert.match(JSON.stringify(auditCopy[language]), new RegExp(action));
  }
});
