import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { once } from "node:events";
import { Readable } from "node:stream";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { readProgress, readReport } from "./diagnostics.mjs";

test("only complete harness progress survives chunking, panic output and stray text", async () => {
  const stream = Readable.from([
    "panic in C:\\synthetic\\profile\\file.rs\r\nLINK re", "ady\r", "\nLINK first\nLINK second\n",
    "LINK stopped https://example.invalid/hidden\nnot SOAK ready\nLINK stopped\n",
    "SOAK ready\nSOAK armed quick\nSOAK round=1 seconds=0 result=classifyTabs grouped=5 review_batches=0\n",
    "SOAK round=2 seconds=900 result=private grouped=0 review_batches=0\n",
    "SOAK round=2 seconds=1800 result=review grouped=0 review_batches=1\nSOAK stopped\n",
  ].map(chunk => Buffer.from(chunk)));
  const received = [];
  readProgress(stream, line => received.push(line));
  await once(stream, "end");
  assert.deepEqual(received, [
    "LINK ready", "LINK first", "LINK second", "LINK stopped", "SOAK ready", "SOAK armed quick",
    "SOAK round=1 seconds=0 result=classifyTabs grouped=5 review_batches=0",
    "SOAK round=2 seconds=1800 result=review grouped=0 review_batches=1", "SOAK stopped",
  ]);
});

test("browser reports keep known counters and stages and drop unrecognized fields", () => {
  for (const data of [
    { ok: true, windows: 2, preserved: 13, grouped: 5, history: 1 },
    { ok: true, mode: "windows", connections: 2, restored: true, deniedBeforePort: true },
    { ok: false, mode: "popup", failure: "popup reload" },
    { ok: false, failure: "tab actions", checks: ["activateTab", "newWindow"] },
  ]) {
    assert.deepEqual(readReport(JSON.stringify({ ...data, extra: "synthetic-private" })), data);
  }
  assert.deepEqual(readReport(JSON.stringify({
    ok: "yes", mode: "private", restored: "yes", failure: "C:\\synthetic\\private",
    grouped: 900000, history: null, connections: -1, alias: "private", nested: { name: "private" },
  })), { ok: false, failure: "browser checks" });
  assert.deepEqual(readReport(JSON.stringify({
    ok: true, checks: ["activateTab", "https://example.invalid/private"],
  })), { ok: false, checks: ["activateTab"], failure: "tab actions" });
});

test("tab actions require all checks even when the browser reports success", () => {
  const options = { tabActions: true };
  for (const data of [{ ok: true }, { ok: true, checks: [] }, { ok: true, checks: ["activateTab"] }]) {
    assert.equal(readReport(JSON.stringify(data), options).ok, false);
  }
});

for (const name of ["run.mjs", "tab-actions.mjs"]) {
  test(name + " hides paths on invalid input without starting a browser", () => {
    const script = fileURLToPath(new URL(name, import.meta.url));
    const result = spawnSync(process.execPath, [script, "synthetic-private/missing.exe", "synthetic-private"], {
      encoding: "utf8", timeout: 5000,
    });
    assert.equal(result.status, 1);
    assert.equal(result.stdout, "");
    assert.match(result.stderr, /^(Fixture failed\.|Expected Windows,)/);
    assert.doesNotMatch(result.stderr, /synthetic-private|file:\/\/|\.mjs:/);
  });
}
