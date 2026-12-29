import assert from "node:assert/strict";
import { test } from "node:test";

import {
  clock,
  dayNames,
  minutes,
  opensOn,
  ownWindow,
  toggled,
} from "../src/maintenance/model.ts";

test("times convert both ways and refuse what is no time", () => {
  for (const value of [0, 59, 60, 1439])
    assert.equal(minutes(clock(value)), value);
  assert.equal(clock(65), "01:05");
  for (const invalid of ["", "24:00", "7:00", "12:60"])
    assert.equal(minutes(invalid), null);
});

test("days are bits from Monday", () => {
  const monday = toggled(0, 0);
  assert.equal(monday, 1);
  assert.equal(toggled(toggled(monday, 6), 0), 64);
  assert.equal(opensOn(64, 6), true);
  assert.equal(opensOn(64, 0), false);
  assert.equal(dayNames("en")[0], "Mon");
  assert.equal(new Set(dayNames("hu")).size, 7);
});

test("a scope without its own window inherits", () => {
  const scope = { level: "site" as const, id: "s", name: "Raktár" };
  const none = {
    days: null,
    start_minute: null,
    duration_minutes: null,
    zone: null,
  };
  assert.equal(ownWindow({ ...scope, ...none }), null);
  const spec = { days: 1, start_minute: 0, duration_minutes: 30, zone: "UTC" };
  assert.deepEqual(ownWindow({ ...scope, ...spec }), spec);
});
