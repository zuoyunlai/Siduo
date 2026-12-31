import assert from "node:assert/strict";
import test from "node:test";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { checkPolicyParity, isWeaker, parseUpstreamVector } from "./check-policy-parity.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");

test("upstream fixtures expose command and verdict", () => {
  const parsed = parseUpstreamVector(
    "command: 'bash -c \"git status && rm -rf ~/\"'\npolicy:\n  rules: []\nexpected_verdict: ask\n",
  );
  assert.equal(parsed.command, 'bash -c "git status && rm -rf ~/"');
  assert.equal(parsed.verdict, "ask");
  assert.equal(parseUpstreamVector("reason: x\n").command, null);
});

test("parity is directional: a stricter host decision is not a deviation", () => {
  assert.equal(isWeaker("prompt", "forbidden"), true);
  assert.equal(isWeaker("allow", "prompt"), true);
  assert.equal(isWeaker("forbidden", "prompt"), false);
  assert.equal(isWeaker("prompt", "prompt"), false);
});

test("the repository passes the policy parity gate", () => {
  assert.deepEqual(checkPolicyParity(root), []);
});
