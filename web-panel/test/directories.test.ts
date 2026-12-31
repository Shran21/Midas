import assert from "node:assert/strict";
import { test } from "node:test";
import { elsewhere, groupFits, returned } from "../src/directories/model.ts";

const state = "ab".repeat(32);

test("only a whole answer of the directory is taken from the address", () => {
  assert.deepEqual(returned(`#oidc=${state}&0.AAA-b_c~d`), {
    state,
    code: "0.AAA-b_c~d",
  });
  assert.equal(returned(""), null);
  assert.equal(returned("#setup=1"), null);
  for (const wrong of ["", "x", state, `${state}&`, `${state}&a b`, `&code`])
    assert.deepEqual(returned(`#oidc=${wrong}`), { state: "", code: "" });
});

test("Entra ID groups are given by number", () => {
  const number = "0f8fad5b-d9cb-469f-a165-70867728950e";
  assert.equal(groupFits("entra", ` ${number.toUpperCase()} `), true);
  assert.equal(groupFits("entra", "Helpers"), false);
  assert.equal(groupFits("adfs", "CEG\\Helpers"), true);
  assert.equal(groupFits("adfs", " x "), false);
});

test("the browser leaves only for a protected page", () => {
  assert.equal(
    elsewhere("https://login.example.com/a"),
    "https://login.example.com/a",
  );
  for (const wrong of ["http://login.example.com", "javascript:alert(1)", ""])
    assert.equal(elsewhere(wrong), null);
});
