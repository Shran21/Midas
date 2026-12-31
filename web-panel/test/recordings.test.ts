import assert from "node:assert/strict";
import { test } from "node:test";
import { clock, condition, type Recording } from "../src/recordings/model.ts";
import { readStats } from "../src/remote/viewerModel.ts";

test("times inside a recording read like a clock", () => {
  assert.equal(clock(0), "00:00");
  assert.equal(clock(65_900), "01:05");
  assert.equal(clock(3_725_000), "1:02:05");
});

test("a recording says why there is nothing to watch", () => {
  const recording: Recording = {
    id: "r",
    device_id: "d",
    device_name: "PC",
    operator_name: null,
    started_at: 1,
    kept_at: null,
    complete: false,
    expires_at: 2,
    parts: [],
  };
  const part = {
    after_ms: 0,
    length_ms: null,
    width: 640,
    height: 360,
    bytes: 9,
  };
  assert.equal(condition(recording), "waiting");
  assert.equal(condition({ ...recording, kept_at: 1 }), "empty");
  assert.equal(condition({ ...recording, kept_at: 1, parts: [part] }), "ready");
});

test("the state of the recording comes only as yes or no", () => {
  const stats = {
    type: "stats",
    auto: true,
    profile: "text",
    width: 1,
    height: 1,
    target_bitrate: 1,
    target_fps: 1,
    sent_bitrate: 1,
    sent_fps: 1,
  };
  const read = (recording: unknown) =>
    readStats(JSON.stringify({ ...stats, recording }))?.recording;
  assert.equal(read(true), true);
  assert.equal(read(false), false);
  assert.equal(read(null), null);
  assert.equal(read("yes"), undefined);
});
