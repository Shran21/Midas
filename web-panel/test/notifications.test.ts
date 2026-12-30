import assert from "node:assert/strict";
import { test } from "node:test";
import { notificationCopy } from "../src/notifications/copy.ts";
import { accepted, addresses } from "../src/notifications/model.ts";

test("addresses come one a line or separated, once each, or not at all", () => {
  assert.deepEqual(addresses("b@example.com\n a@example.com, b@example.com;"), [
    "a@example.com",
    "b@example.com",
  ]);
  assert.deepEqual(addresses("  "), []);
  assert.equal(addresses("a@example.com nobody"), null);
  const many = Array.from({ length: 21 }, (_, i) => `a${i}@example.com`);
  assert.equal(addresses(many.join("\n")), null);
});

test("only the chosen service's own webhook address is sent to the server", () => {
  assert.ok(accepted("slack", "https://hooks.slack.com/services/x"));
  assert.ok(accepted("teams", "https://a.webhook.office.com/webhookb2/x"));
  assert.ok(!accepted("teams", "https://hooks.slack.com/services/x"));
  for (const url of [
    "http://hooks.slack.com/x",
    "https://hooks.slack.com:8443/x",
    "https://u:p@hooks.slack.com/x",
    "https://hooks.slack.com.example.com/x",
    "hooks.slack.com",
  ])
    assert.ok(!accepted("slack", url), url);
});

test("every reason of the server has words in both languages", () => {
  const { hu, en } = notificationCopy;
  assert.deepEqual(Object.keys(hu.reasons), Object.keys(en.reasons));
});
