import { createInterface } from "node:readline";

const stages = new Set([
  "startup", "connection", "schedule", "permissions", "reconnect", "proxy", "release",
  "popup startup", "popup reload", "tab actions",
]);
const checks = [
  "activateTab", "newWindow", "moveTab", "pinTab", "pinned close blocked", "unpinTab",
  "page protection", "removeRule", "groupTabs", "ungroup", "closeDuplicates", "closeTab",
  "reopen", "ticket reuse blocked", "discardTab", "reload", "final tabs", "saved history",
];

// Rebuild the report at the loopback boundary. Never echo arbitrary fields,
// even on a successful run or when an older fixture sends raw error text.
export function readReport(body, { tabActions = false } = {}) {
  const data = JSON.parse(body);
  const report = { ok: data?.ok === true };
  if (!report.ok) report.failure = stages.has(data?.failure) ? data.failure : "browser checks";
  if (["tabs", "windows", "popup"].includes(data?.mode)) report.mode = data.mode;
  for (const key of ["deniedBeforePort", "restored"]) {
    if (typeof data?.[key] === "boolean") report[key] = data[key];
  }
  for (const key of ["windows", "preserved", "grouped", "history", "connections"]) {
    const value = data?.[key];
    if (Number.isInteger(value) && value >= 0 && value <= 500) report[key] = value;
  }
  if (tabActions && !Array.isArray(data?.checks)) return { ok: false, failure: "tab actions" };
  if (Array.isArray(data?.checks)) {
    report.checks = data.checks.filter((name, index) => name === checks[index]);
    if (report.checks.length !== data.checks.length || (report.ok && report.checks.length !== checks.length)) {
      report.ok = false;
      report.failure = "tab actions";
    }
  }
  return report;
}

const milestone = /^(?:LINK (?:ready|first|second|stopped)|SOAK (?:ready|armed (?:quick|realtime|hour)|stopped))$/;
const round = /^SOAK round=[1-4] seconds=\d{1,4} result=(?:classifyTabs|empty|review) grouped=\d{1,3} review_batches=\d{1,3}$/;

// Rust stderr may interleave assertions with progress, and a single write can
// span chunks. Use only complete, known lines for both logging and handshakes.
export function readProgress(stream, accept) {
  const lines = createInterface({ input: stream, crlfDelay: Infinity });
  lines.on("line", line => {
    if (milestone.test(line) || round.test(line)) accept(line);
  });
}
