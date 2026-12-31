import assert from "node:assert/strict";
import { test } from "node:test";
import { daysOf, lastMonth, recipientsOf } from "../src/reports/model.ts";

test("the last whole month is offered, also across the year", () => {
  assert.deepEqual(lastMonth("2027-01-15"), {
    from: "2026-12-01",
    until: "2026-12-31",
  });
  assert.deepEqual(lastMonth("2028-03-01"), {
    from: "2028-02-01",
    until: "2028-02-29",
  });
});

test("both ends count, and no more than the server keeps", () => {
  assert.equal(daysOf("2026-12-01", "2026-12-31"), 31);
  assert.equal(daysOf("2026-12-01", "2026-12-01"), 1);
  // The clocks change in between.
  assert.equal(daysOf("2026-10-01", "2026-10-31"), 31);
  assert.equal(daysOf("2026-12-02", "2026-12-01"), null);
  assert.equal(daysOf("2026-01-01", "2026-04-02"), 92);
  assert.equal(daysOf("2026-01-01", "2026-04-03"), null);
  assert.equal(daysOf("", "2026-12-01"), null);
});

test("addresses are taken however they are separated", () => {
  assert.deepEqual(recipientsOf("a@b.hu, c@d.example;e@f.hu\n"), [
    "a@b.hu",
    "c@d.example",
    "e@f.hu",
  ]);
  for (const wrong of [
    "",
    "a",
    "a@b",
    "a@b.hu x",
    Array(12).fill("a@b.hu").join(),
  ])
    assert.equal(recipientsOf(wrong), null);
});
