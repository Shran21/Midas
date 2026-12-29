import assert from "node:assert/strict";
import { test } from "node:test";

import {
  draftFor,
  draftProblem,
  emptyDraft,
  runsOn,
  runValues,
  succeeded,
  versionSpec,
} from "../src/scripts/model.ts";

const parameter = (changes = {}) => ({
  name: "Folder",
  label: "",
  required: false,
  secret: false,
  ...changes,
});
const draft = (changes = {}) => ({
  ...emptyDraft(),
  name: "Takarítás",
  body: "Get-Date",
  ...changes,
});

test("the editor points at what the server would refuse", () => {
  assert.equal(draftProblem(draft()), null);
  for (const [changes, problem] of [
    [{ name: " " }, "name"],
    [{ body: "\n" }, "body"],
    [{ body: "ő".repeat(32_769) }, "body"],
    [{ parameters: [parameter({ name: "1st" })] }, "parameters"],
    [
      { parameters: [parameter(), parameter({ name: "FOLDER" })] },
      "parameters",
    ],
    [{ timeout: "0" }, "timeout"],
    [{ timeout: "3601" }, "timeout"],
    [{ timeout: "1.5" }, "timeout"],
  ] as const)
    assert.equal(draftProblem(draft(changes)), problem);
  assert.equal(draftProblem(draft({ body: "ő".repeat(32_768) })), null);
});

test("a secret parameter never carries a default", () => {
  const spec = versionSpec(
    draft({
      parameters: [
        parameter({ default: "C:\\Temp" }),
        parameter({ name: "Token", secret: true, default: "hunter2" }),
      ],
    }),
  );
  assert.equal(spec.parameters[0].default, "C:\\Temp");
  assert.equal("default" in spec.parameters[1], false);
  assert.equal(spec.timeout_seconds, 300);
});

test("editing starts from the chosen version and an empty note", () => {
  const script = {
    id: "s",
    name: "Név",
    description: "Leírás",
    archived: false,
    version: 2,
    language: "cmd" as const,
    updated_at: 1,
    versions: [],
  };
  const version = {
    version: 1,
    sha256: "",
    language: "bash" as const,
    body: "id",
    parameters: [],
    timeout_seconds: 9,
    note: "első",
  };
  const loaded = draftFor(script, version);
  assert.deepEqual(
    [loaded.name, loaded.language, loaded.body, loaded.timeout, loaded.note],
    ["Név", "bash", "id", "9", ""],
  );
});

test("a run sends only what was entered and names what is missing", () => {
  const parameters = [
    parameter({ required: true }),
    parameter({ name: "Days", required: true, default: "7" }),
    parameter({ name: "Note" }),
  ];
  assert.deepEqual(runValues(parameters, { Note: "x" }), {
    values: { Note: "x" },
    missing: ["Folder"],
  });
  assert.deepEqual(runValues(parameters, { Folder: "a", Days: "" }), {
    values: { Folder: "a" },
    missing: [],
  });
});

test("only a zero exit code counts as success, and languages fit the platform", () => {
  assert.equal(succeeded({ status: "exited", exit_code: 0 }), true);
  assert.equal(succeeded({ status: "exited", exit_code: 1 }), false);
  assert.equal(succeeded({ status: "lost", exit_code: null }), false);
  assert.equal(runsOn("bash", "windows"), false);
  assert.equal(runsOn("cmd", "linux"), false);
  assert.equal(runsOn("powershell7", "linux"), true);
});
