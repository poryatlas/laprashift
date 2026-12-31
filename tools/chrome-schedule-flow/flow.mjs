import { createBridge } from "./bridge.mjs";
import { base, host } from "./settings.mjs";

const pause = ms => new Promise(resolve => setTimeout(resolve, ms));
function check(value, reason) { if (!value) throw Error(reason); }
async function waitFor(read) {
  for (let index = 0; index < 180; index++) {
    const result = await read();
    if (result) return result;
    await pause(100);
  }
  throw Error("fixture load timeout");
}

chrome.runtime.onInstalled.addListener(async () => {
  const owned = new Set();
  const report = { ok: false };
  let stage = "startup";
  try {
    const first = await waitFor(async () => (await chrome.tabs.query({})).find(tab =>
      tab.url === base + "0" || tab.pendingUrl === base + "0"));
    const windowId = first.windowId;
    check((await chrome.tabs.query({})).length === 1, "unexpected startup tabs");
    owned.add(windowId);
    const active = await chrome.tabs.create({ windowId, active: true, url: base + "0" });
    await chrome.tabs.remove(first.id);
    const other = await chrome.windows.create({ url: base + "20", focused: false });
    owned.add(other.id);
    for (const i of [21,22]) await chrome.tabs.create({ windowId: other.id, active: false, url: base + i });
    const candidates = [];
    for (const i of [1,2,3,4,5,6,7,8,8]) {
      const tab = await chrome.tabs.create({ windowId, active: i === 6, pinned: i === 7, url: base + i });
      if (i < 6) candidates.push(tab.id);
    }
    await chrome.tabs.update(active.id, { active: true });
    await waitFor(async () => {
      const tabs = await chrome.tabs.query({});
      return tabs.length === 13 && tabs.every(t => t.url.startsWith(base) && !t.pendingUrl &&
        t.status === "complete" && t.title.startsWith("Fixture "));
    });
    const before = await chrome.tabs.query({});
    // Use an actual native port so that extension lifetime matches the desktop app.
    let resolveClosed;
    const closed = new Promise(resolve => { resolveClosed = resolve; });
    const popup = createBridge({
      windows: chrome.windows, tabs: chrome.tabs, tabGroups: chrome.tabGroups,
      proxy: chrome.proxy, permissions: chrome.permissions, storage: chrome.storage,
      runtime: { connectNative() {
        const port = chrome.runtime.connectNative(host);
        port.onDisconnect.addListener(() => {
          void chrome.runtime.lastError;
          resolveClosed();
        });
        return port;
      } },
    });
    stage = "connection";
    const connected = await popup({ action: "connect", alias: "Schedule QA", tabsEnabled: true });
    check(connected.state === "connecting" || connected.state === "connected", "bridge connection");
    stage = "schedule";
    await closed;
    const after = await chrome.tabs.query({});
    check(after.length === before.length && after.every(t => before.some(b =>
      t.id === b.id && t.url === b.url && t.windowId === b.windowId && t.active === b.active &&
      t.pinned === b.pinned && t.discarded === b.discarded)), "unexpected tab change");
    const groups = await chrome.tabGroups.query({});
    check(groups.length === 1 && groups[0].windowId === windowId, "wrong window or group count");
    const grouped = after.filter(t => t.groupId !== -1);
    check(grouped.length === 5 && grouped.every(t => candidates.includes(t.id)), "group membership");
    const events = (await chrome.storage.local.get("organizationHistory")).organizationHistory.filter(h => h.kind === "classifyTabs");
    check(events.length === 1 && events[0].completed === 5 && events[0].status === "done", "history");
    report.ok = true;
    report.windows = 2;
    report.preserved = after.length;
    report.grouped = grouped.length;
    report.history = events.length;
  } catch {
    report.failure = stage;
  } finally {
    try {
      await fetch(base + "report", { method: "POST", body: JSON.stringify(report) });
    } finally {
      for (const id of [...owned].reverse()) await chrome.windows.remove(id).catch(() => {});
    }
  }
});
