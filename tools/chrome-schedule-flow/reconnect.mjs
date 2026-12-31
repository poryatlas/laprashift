// Runs only in the disposable unpacked copy. The production bridge performs
// all reads and mutations. Only the temporary native host name differs.
import { createBridge } from "./bridge.mjs";
import { errorCode, execute, readProxy, tabPermissions } from "./profile.mjs";
import { base, host, local, competitor, mode } from "./settings.mjs";

const signal = key => fetch(base + key, { method: "POST" });
const pause = () => new Promise(resolve => setTimeout(resolve, 80));
function check(value, reason) {
  if (!value) throw Error(reason);
}
async function until(test, reason) {
  for (let i = 0; i < 150; i++) {
    const result = await test();
    if (result) return result;
    await pause();
  }
  throw Error(reason);
}
const waitSignal = key => until(async () => {
  const state = await (await fetch(base + "signals")).json();
  check(!state.includes("peerFailed"), "peer failed");
  return state.includes(key);
}, "waiting for " + key);
async function route(name) {
  const url = "http://route.invalid" + new URL(base).pathname + "check";
  const response = await fetch(url, { cache: "no-store", credentials: "omit", redirect: "error" });
  check(response.ok && await response.text() === name, "route " + name);
}

async function raceDuringWrite() {
  const proxy = await readProxy(chrome);
  const { value: proxyValue } = await chrome.proxy.settings.get({ incognito: false });
  check(proxy.control === "ours" && proxy.port === local, "missing prior setting");
  // Insert the competing write between the real browser write and readback.
  // All proxy operations, including the compensating write, still go to Chrome.
  const settings = {
    get: options => chrome.proxy.settings.get(options),
    set: async options => {
      await chrome.proxy.settings.set(options);
      if (options.value.mode === "direct") {
        await signal("race");
        await waitSignal("covered");
      }
    },
  };
  const command = { kind: "setProxy", revision: 1, mode: "direct" };
  const snapshot = { profile: { proxy, revision: 1 }, proxyValue };
  const code = await execute({ proxy: { settings } }, {}, snapshot, command).then(() => "ok", errorCode);
  check(code === "verify", "unverified setting not reported");
  await route("peer");
  await signal("restore");
  await waitSignal("uncovered");
  const restored = await readProxy(chrome);
  check(restored.control === "ours" && restored.port === local, "previous setting lost");
  await route("local");
}

chrome.runtime.onInstalled.addListener(async () => {
  const report = { ok: false, mode };
  let stage = "startup";
  let windowId;
  let ports = 0;
  const tabsEnabled = mode === "tabs";
  const popup = createBridge({
    windows: chrome.windows, tabs: chrome.tabs, tabGroups: chrome.tabGroups,
    proxy: chrome.proxy, permissions: chrome.permissions, storage: chrome.storage,
    runtime: {
      get lastError() { return chrome.runtime.lastError; },
      connectNative() {
        ports++;
        return chrome.runtime.connectNative(host);
      },
    },
  });
  const status = () => popup({ action: "status" });
  const connect = (tabs = tabsEnabled) => popup({ action: "connect", alias: "Reconnect QA", tabsEnabled: tabs });
  const state = expected => until(async () => {
    const value = await status();
    return value.state === expected && value;
  }, "waiting for " + expected);
  try {
    const first = await until(async () => {
      const pages = await chrome.tabs.query({});
      return pages.length === 1 && pages.find(p => p.url === base + "0" || p.pendingUrl === base + "0");
    }, "fixture startup");
    windowId = first.windowId;
    // Headless Chrome can keep its startup navigation pending until the
    // first real tab is created. Only replace the owned, token-matched tab.
    const page = await chrome.tabs.create({ windowId, active: true, url: base + "1" });
    await chrome.tabs.remove(first.id);
    await until(async () => {
      const tab = await chrome.tabs.get(page.id);
      return tab.status === "complete" && tab.url === base + "1" && !tab.pendingUrl;
    }, "fixture page");
    stage = "permissions";
    check(await chrome.permissions.contains(tabPermissions) === tabsEnabled, "wrong initial permissions");
    const initial = await status();
    check(initial.proxy.control === "available", "unexpected initial proxy");
    if (!tabsEnabled) {
      const denied = await connect(true);
      check(denied.state === "offline" && denied.notice === "permission" && !ports, "ungranted read");
      report.deniedBeforePort = true;
    }
    stage = "connection";
    await connect();
    const firstLink = await state("connected");
    check(firstLink.tabsEnabled === tabsEnabled, "first scope");
    const id = (await chrome.storage.local.get("profileId")).profileId;
    await state("offline");
    check(ports === 1 && id, "unexpected reconnect");
    stage = "reconnect";
    await connect();
    const second = await state("connected");
    await waitSignal("second");
    check(ports === 2 && second.tabsEnabled === tabsEnabled &&
      (await chrome.storage.local.get("profileId")).profileId === id, "second scope or identity");
    check(second.proxy.control === "ours" && second.proxy.port === local, "lost proxy on reconnect");
    stage = "proxy";
    report.connections = ports;
    await route("local");
    await raceDuringWrite();
    report.restored = true;
    await signal("take");
    await waitSignal("controlled");
    const masked = await status();
    check(masked.proxy.control === "other" && masked.proxy.port === competitor, "peer control");
    await route("peer");
    stage = "release";
    await popup({ action: "disconnect" });
    await state("offline");
    const cleared = await popup({ action: "release" });
    check(cleared.notice === "released" && cleared.proxy.control === "other" &&
      cleared.proxy.port === competitor && cleared.state === "offline", "offline release");
    await route("peer");
    await signal("cleared");
    await waitSignal("released");
    const after = await status();
    check(after.proxy.control === initial.proxy.control && after.proxy.mode === initial.proxy.mode &&
      after.proxy.port === initial.proxy.port && ports === 2, "old proxy returned");
    report.ok = true;
  } catch {
    report.failure = stage;
  } finally {
    try {
      await fetch(base + "report", { method: "POST", body: JSON.stringify(report) });
    } finally {
      if (windowId !== undefined) await chrome.windows.remove(windowId).catch(() => {});
    }
  }
});
