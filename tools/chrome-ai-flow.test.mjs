import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { readReport } from "./chrome-ai-flow/diagnostics.mjs";

const recorded = {
  ok: true, tabs: 100, ms: { setup: 137, refresh: 7.1, group: 142, restore: 91 },
  checks: [
    "cross-window rejected", "pinned rejected", "page rule enforced", "stale preview rejected",
    "confirmed name and members", "undo available", "ungrouped", "consumed ticket rejected",
    "other window unchanged", "loopback proxy read back", "no direct fallback on proxy disconnect",
    "local proxy recovered", "direct mode read back", "explicit direct path verified",
    "profile proxy released and restored",
  ],
};

test("AI fixture preserves completed checks and timings without model or browser text", () => {
  const input = { ...recorded, plan: { name: "synthetic-private" }, ms: { ...recorded.ms, extra: "private" } };
  assert.deepEqual(readReport(JSON.stringify(input), 100), recorded);
  assert.equal(readReport(JSON.stringify(input), 500).ok, false);
});

test("AI fixture limits failure reports to known stages, completed checks and bounded measurements", () => {
  const input = {
    ok: true, tabs: 100, checks: ["cross-window rejected", "https://example.invalid/private"],
    ms: { setup: 100, refresh: -1, group: 500000, restore: "synthetic-private" },
    failure: "C:\\synthetic\\private",
  };
  const expected = {
    ok: false, tabs: 100, checks: ["cross-window rejected"], ms: { setup: 100 }, failure: "browser checks",
  };
  assert.deepEqual(readReport(JSON.stringify(input), 100), expected);
  input.failure = "proxy";
  assert.deepEqual(readReport(JSON.stringify(input), 100), { ...expected, failure: "proxy" });
});

test("AI fixture does not print filesystem errors or CLI arguments on startup failure", () => {
  const script = fileURLToPath(new URL("./chrome-ai-flow/run.mjs", import.meta.url));
  const result = spawnSync(process.execPath, [script, "synthetic-private/missing.exe", "100", "synthetic-plan"], {
    // This is a local startup failure. Keep Node's optional env-proxy
    // initialization warning out of the fixture's stderr contract.
    env: { ...process.env, NODE_USE_ENV_PROXY: "0" },
    encoding: "utf8", timeout: 5000,
  });
  assert.equal(result.status, 1);
  assert.equal(result.stdout, "");
  assert.match(result.stderr, /^Fixture failed\./);
  assert.doesNotMatch(result.stderr, /synthetic-private|synthetic-plan|file:\/\/|\.mjs:/);
});
