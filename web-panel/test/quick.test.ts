import assert from "node:assert/strict";
import { test } from "node:test";
import { codeOf, programAddress } from "../src/quick/model.ts";

test("a code is nine digits, however it is spaced", () => {
  for (const text of ["123456789", "123 456 789", " 123-456-789 "])
    assert.equal(codeOf(text), "123456789");
  for (const text of ["", "12345678", "1234567890", "12345678a"])
    assert.equal(codeOf(text), null, text);
  assert.equal(
    programAddress("https://a.example"),
    "https://a.example/quick/windows",
  );
});
