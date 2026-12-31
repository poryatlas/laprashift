const stages = ["startup", "connection", "protection", "revision", "group", "restore", "proxy"];
const checks = [
  "cross-window rejected", "pinned rejected", "page rule enforced", "stale preview rejected",
  "confirmed name and members", "undo available", "ungrouped", "consumed ticket rejected",
  "other window unchanged", "loopback proxy read back", "no direct fallback on proxy disconnect",
  "local proxy recovered", "direct mode read back", "explicit direct path verified",
  "profile proxy released and restored",
];
const timings = ["setup", "refresh", "group", "restore"];

// The loopback report is diagnostic input. Keep fixed labels and bounded
// measurements only, even when a browser sends extra fields on success.
export function readReport(body, count) {
  const data = JSON.parse(body);
  const report = { ok: false, tabs: count, checks: [], ms: {} };
  if (Array.isArray(data?.checks)) {
    for (const name of checks) {
      if (data.checks[report.checks.length] !== name) break;
      report.checks.push(name);
    }
  }
  for (const key of timings) {
    const value = data?.ms?.[key];
    if (Number.isFinite(value) && value >= 0 && value <= 180_000) report.ms[key] = value;
  }
  report.ok = data?.ok === true && data.tabs === count && report.checks.length === checks.length &&
    data.checks.length === checks.length && Object.keys(report.ms).length === timings.length;
  if (!report.ok) report.failure = stages.includes(data?.failure) ? data.failure : "browser checks";
  return report;
}
