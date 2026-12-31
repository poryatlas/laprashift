import { createBridge } from "./bridge.mjs";
import settings from "./settings.mjs";

const { base, count, plan, titles } = settings;
const owned = new Set();
const report = { ok: false, tabs: count, checks: [], ms: {} };
let stage = "startup";
const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
const elapsed = start => Math.round((performance.now() - start) * 10) / 10;
function check(value, message) {
  if (!value) throw Error(message);
}

async function waitFor(read, label) {
  const start = performance.now();
  while (performance.now() - start < (label === "isolated startup page" ? 9000 : 60_000)) {
    const value = await read();
    if (value) return value;
    await sleep(100);
  }
  throw Error("Timeout awaiting " + label);
}

// Only replace the native port. All browser events and mutations use Chrome.
async function connect() {
  let receive, profile, reply, request = 0;
  const port = {
    onMessage: { addListener(fn) { receive = fn; } },
    onDisconnect: { addListener() {} },
    disconnect() {},
    postMessage(message) {
      if (message.type === "snapshot") profile = structuredClone(message.profile);
      if (message.type === "result" && message.request === request) reply(message);
    },
  };
  const popup = createBridge({
    windows: chrome.windows, tabs: chrome.tabs, tabGroups: chrome.tabGroups,
    proxy: chrome.proxy, permissions: chrome.permissions, storage: chrome.storage,
    runtime: { connectNative: () => port },
  });
  const status = await popup({ action: "connect", alias: "Fixture", tabsEnabled: true });
  check(status.state === "connecting" && profile, "Bridge failed to connect");
  receive({ type: "ready", session: 1 });

  // One in-flight desktop command, just like the UI. Never retry a write.
  async function command(action, expectedError) {
    const start = performance.now();
    let timeout;
    const result = await new Promise((resolve, reject) => {
      timeout = setTimeout(() => reject(Error(action.kind + " timed out")), 15_000);
      reply = resolve;
      receive({ type: "command", request: ++request, revision: profile.revision, ...action });
    }).finally(() => clearTimeout(timeout));
    check(result.ok === !expectedError && result.error === expectedError,
      action.kind + " returned " + (result.error ?? "ok") + ", expected " + (expectedError ?? "ok"));
    return elapsed(start);
  }
  return { command, snapshot: () => profile };
}

async function checkProxy(command, snapshot) {
  const address = new URL(base);
  const port = settings.proxyPort;
  check(address.protocol === "http:" && address.hostname === "127.0.0.1" && port > 0,
    "Expected the loopback fixture server");
  const probe = async phase => {
    const url = new URL(phase, base);
    url.hostname = "route.laprashift.test";
    const response = await fetch(url, {
      credentials: "omit", cache: "no-store", redirect: "error", signal: AbortSignal.timeout(8000),
    });
    return response.text();
  };
  const read = () => chrome.proxy.settings.get({ incognito: false });
  const original = await read();
  const before = snapshot().proxy;
  check(original.levelOfControl === "controllable_by_this_extension" && before.control === "available",
    "Isolated profile proxy unavailable");
  try {
    await command({ kind: "setProxy", mode: "local", port });
    const local = await read();
    const server = local.value.rules?.singleProxy;
    check(local.levelOfControl === "controlled_by_this_extension" && local.value.mode === "fixed_servers" &&
      server?.host === address.hostname && server.port === port && (server.scheme ?? "http") === "http" &&
      snapshot().proxy.mode === "local" && snapshot().proxy.port === port && snapshot().proxy.control === "ours",
      "Loopback proxy readback mismatch");
    report.checks.push("loopback proxy read back");
    check(await probe("before") === "proxy", "Initial request did not reach the local proxy");
    let disconnected = false;
    try { await probe("outage"); } catch { disconnected = true; }
    check(disconnected, "Interrupted request unexpectedly succeeded");
    check((await read()).value.mode === "fixed_servers", "Proxy selection changed during outage");
    check(await probe("recovered") === "proxy", "New request did not recover via the same proxy");
    report.checks.push("no direct fallback on proxy disconnect", "local proxy recovered");

    await command({ kind: "setProxy", mode: "direct" });
    const direct = await read();
    check(direct.levelOfControl === "controlled_by_this_extension" && direct.value.mode === "direct" &&
      snapshot().proxy.control === "ours" && snapshot().proxy.mode === "direct" && snapshot().proxy.port === null,
      "Direct mode readback mismatch");
    check(await probe("direct") === "origin", "Explicit direct request did not reach the origin");
    report.checks.push("direct mode read back", "explicit direct path verified");
  } finally {
    if ((await read()).levelOfControl === "controlled_by_this_extension") {
      await command({ kind: "setProxy", mode: "release" });
    }
  }
  const after = await read();
  check(after.levelOfControl === original.levelOfControl &&
    JSON.stringify(after.value) === JSON.stringify(original.value) &&
    snapshot().proxy.control === before.control && snapshot().proxy.mode === before.mode &&
    snapshot().proxy.port === before.port, "Original proxy settings not restored");
  report.checks.push("profile proxy released and restored");
}

async function run() {
  const first = await waitFor(async () => {
    const tabs = await chrome.tabs.query({});
    return tabs.find(t => t.url === base + "0" || t.pendingUrl === base + "0");
  }, "isolated startup page");
  const windowId = first.windowId;
  owned.add(windowId);
  check((await chrome.tabs.query({})).length === 1, "Unexpected startup tabs");
  // Headless Chrome can defer command-line navigation indefinitely while
  // onInstalled is active. Replace only our isolated, nonce-bound startup tab.
  await chrome.tabs.create({windowId, active: true, url: base + "0"});
  await chrome.tabs.remove(first.id);
  const start = performance.now();
  const other = await chrome.windows.create({ url: base + (count - 1), focused: false });
  owned.add(other.id);
  for (let i = 1; i < count - 1; i++) {
    await chrome.tabs.create({ windowId, active: false, url: base + i, pinned: i === 5 });
  }
  await waitFor(async () => {
    const tabs = await chrome.tabs.query({});
    return tabs.length === count && tabs.every(t => t.url.startsWith(base) &&
      !t.pendingUrl && t.status === "complete" && !!t.title);
  }, "all fixture pages");
  report.ms.setup = elapsed(start);
  stage = "connection";
  const { command, snapshot } = await connect();
  report.ms.refresh = await command({ kind: "refresh" });
  const current = () => snapshot().windows.find(w => w.id === windowId);
  check(snapshot().windows.length === 2 && current().tabs.length === count - 1, "Window scope");
  const locate = index => current().tabs.find(t => t.title === (titles[index] ?? "Fixture " + index));
  const selected = plan.ids.map(locate);
  check(selected.every(t => t?.host === "127.0.0.1" && !t.active && !t.pinned && !t.loading) &&
    locate(3) && locate(5)?.pinned, "Fixture tab selection");
  const ids = selected.map(t => t.id);
  const foreign = (await chrome.tabs.query({ windowId: other.id }))[0];
  const proposal = { kind: "groupTabs", windowId, tabIds: ids, name: plan.name };
  const noGroup = async () => check((await chrome.tabGroups.query({})).length === 0,
    "Unexpected group in the test profile");
  await noGroup();

  stage = "protection";
  await command({ ...proposal, tabIds: [ids[0], foreign.id] }, "stale");
  await command({ ...proposal, tabIds: [ids[0], locate(5).id] }, "protected");
  const protectedId = locate(4).id;
  await command({ kind: "protectPage", windowId, tabIds: [protectedId] });
  check(locate(4).protection === "page", "Missing protection rule");
  await command({ ...proposal, tabIds: [ids[0], protectedId] }, "protected");
  await noGroup();
  report.checks.push("cross-window rejected", "pinned rejected", "page rule enforced");

  stage = "revision";
  const revision = snapshot().revision;
  await chrome.tabs.update(locate(6).id, { url: base + count });
  await waitFor(async () => {
    const tab = (await chrome.tabs.query({ windowId })).find(t => t.url === base + count);
    return tab?.status === "complete" && tab.title === "Fixture " + count;
  }, "new revision");
  await command({ ...proposal, revision }, "stale");
  await noGroup();
  check(snapshot().organizer.history.length === 0, "Rejected plan recorded a mutation");
  report.checks.push("stale preview rejected");

  // Confirm the selected proposal once, using the refreshed desktop revision.
  stage = "group";
  report.ms.group = await command(proposal);
  const groups = await chrome.tabGroups.query({});
  check(groups.length === 1 && groups[0].windowId === windowId &&
    groups[0].title === plan.name, "Incorrect group name or window");
  const members = await chrome.tabs.query({ groupId: groups[0].id });
  check(members.length === ids.length && members.every(t => ids.includes(t.id)), "Wrong members");
  const entry = snapshot().organizer.history[0];
  check(entry?.kind === "groupTabs" && entry.status === "done" && entry.completed === ids.length &&
    entry.expiresAt > Date.now(), "Missing recovery ticket");
  report.checks.push("confirmed name and members", "undo available");

  stage = "restore";
  const restore = { kind: "restore", entryId: entry.id };
  report.ms.restore = await command(restore);
  await noGroup();
  check(snapshot().organizer.history[0].status === "restored" &&
    selected.every(t => current().tabs.some(live => live.id === t.id && !live.grouped)),
    "Undo did not restore all members");
  await command(restore, "expired");
  const outside = await chrome.tabs.query({ windowId: other.id });
  check(outside.length === 1 && outside[0].url === foreign.url && outside[0].id === foreign.id &&
    outside[0].groupId === -1 && (await chrome.tabs.query({})).length === count,
    "Other window or tab count changed");
  report.checks.push("ungrouped", "consumed ticket rejected", "other window unchanged");
  stage = "proxy";
  await checkProxy(command, snapshot);
  report.ok = true;
}

chrome.runtime.onInstalled.addListener(async () => {
  // Leave time before the launcher's deadline to report and exit normally.
  let timer;
  try {
    await Promise.race([
      run(),
      new Promise((_, reject) => {
        timer = setTimeout(() => reject(Error("Test deadline reached")), 145_000);
      }),
    ]);
  } catch {
    report.failure = stage;
  } finally {
    clearTimeout(timer);
    try {
      await fetch(base + "report", {
        method: "POST", body: JSON.stringify(report), signal: AbortSignal.timeout(5_000),
      });
    } finally {
      // Also cover a timeout before the initial fixture finished loading.
      for (const tab of await chrome.tabs.query({})) {
        if (tab.url === base + "0" || tab.pendingUrl === base + "0") owned.add(tab.windowId);
      }
      for (const id of [...owned].reverse()) {
        await chrome.windows.remove(id).catch(() => {}); // Already closed.
      }
    }
  }
});
