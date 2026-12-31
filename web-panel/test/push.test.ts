import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { test } from "node:test";
import {
  ability,
  alertsOf,
  browserName,
  digestOf,
  fromBase64Url,
} from "../src/push/model.ts";

const IPHONE =
  "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1";
const ANDROID =
  "Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Mobile Safari/537.36";
const MAC =
  "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15";

test("an iPhone has to have the app on its Home Screen first", () => {
  const base = {
    push: true,
    permission: "default" as const,
    agent: ANDROID,
    touch: 5,
    installed: false,
  };
  assert.equal(ability(base), "ready");
  assert.equal(ability({ ...base, agent: IPHONE, push: false }), "install");
  assert.equal(ability({ ...base, agent: IPHONE, installed: true }), "ready");
  assert.equal(
    ability({ ...base, agent: MAC, touch: 5 }),
    "install",
    "an iPad",
  );
  assert.equal(ability({ ...base, agent: MAC, touch: 0 }), "ready");
  assert.equal(ability({ ...base, permission: "denied" }), "blocked");
  assert.equal(ability({ ...base, push: false }), "unsupported");
});

test("browsers get names people know", () => {
  assert.equal(browserName(IPHONE), "Safari · iPhone");
  assert.equal(browserName(ANDROID), "Chrome · Android");
  assert.equal(browserName(""), "MIDAS");
});

test("keys and addresses are written as the server writes them", async () => {
  assert.deepEqual([...fromBase64Url("-_8A")], [251, 255, 0]);
  const address = "https://web.push.apple.com/x";
  assert.equal(
    await digestOf(address),
    createHash("sha256").update(address).digest("hex"),
  );
});

test("a tapped message names one customer or nothing", () => {
  const tenant = "0f8fad5b-d9cb-469f-a165-70867728950e";
  assert.equal(alertsOf(`#alerts=${tenant}`), tenant);
  for (const wrong of ["", "#alerts=", "#alerts=../x", `#oidc=${tenant}`])
    assert.equal(alertsOf(wrong), null);
});
