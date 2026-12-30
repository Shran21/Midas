import assert from "node:assert/strict";
import { test } from "node:test";

import { emptyDraft, newPackage, PART, parts } from "../src/packages/model.ts";
import { ending } from "../src/patches/model.ts";

const exe = { name: "Setup.EXE", size: 10 };
const msi = { name: "tool.msi", size: 10 };
const draft = (changes = {}) => ({
  ...emptyDraft,
  name: "Eszköz",
  version: "1.0",
  signer: "Example Kft.",
  detectName: "Eszköz",
  detectVersion: "1.0",
  ...changes,
});

test("the form names the first thing the server would refuse", () => {
  for (const [changes, file, problem] of [
    [{}, null, "file"],
    [{}, { name: "a.zip", size: 1 }, "file"],
    [{ version: " " }, exe, "name"],
    [{ signer: "" }, exe, "signer"],
    [{ arguments: "/S" }, msi, "arguments"],
    [{ codes: "1, x" }, exe, "codes"],
    [{ detectVersion: "" }, exe, "detection"],
  ] as const)
    assert.equal(newPackage(draft(changes), file), problem);
});

test("arguments go one by one and an MSI needs no detection", () => {
  const wanted = newPackage(
    draft({ arguments: "/S\n /D=C:\\Program Files \n", codes: "2, 5" }),
    exe,
  );
  assert.ok(typeof wanted === "object");
  assert.deepEqual(wanted.arguments, ["/S", "/D=C:\\Program Files"]);
  assert.deepEqual(wanted.success_codes, [2, 5]);
  const installer = newPackage(draft({ unsigned: true }), msi);
  assert.ok(typeof installer === "object");
  assert.deepEqual(
    [installer.detect_name, installer.signer, installer.unsigned],
    ["", "", true],
  );
});

test("a file is cut into whole parts and a rest", () => {
  assert.deepEqual(parts(PART), [[0, PART]]);
  assert.deepEqual(parts(PART + 5), [
    [0, PART],
    [PART, PART + 5],
  ]);
});

test("installers end with exit codes, Windows with its own errors", () => {
  assert.equal(ending("package", "failed", 1603), "1603");
  assert.equal(ending("package", "installed", 3010), "3010");
  assert.equal(ending("package", "installed", 0), null);
  assert.equal(ending("package", "signature", -2146762496), "0x800B0100");
  assert.equal(ending("windows", "failed", -2145124329), "0x80240017");
});
