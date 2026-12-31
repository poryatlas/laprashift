// Run a copy of the production extension in a new Chrome for Testing profile.
// The service worker below substitutes only the desktop end of the native port.
import { FixtureError, runFixture } from "../browser-fixture.mjs";
import { readReport } from "./diagnostics.mjs";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { lstat, mkdir, mkdtemp, readFile, realpath, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { basename, dirname, join } from "node:path";

function install(createBridge, base) {
  function check(ok, reason) { if (!ok) throw Error(reason); }
  async function waitFor(read, label) {
    for (let n = 0; n < 120; n++) {
      const value = await read();
      if (value) return value;
      await new Promise(resolve => setTimeout(resolve, 100));
    }
    throw Error("Timeout awaiting " + label);
  }

  async function connect() {
    let receive, reply, profile, request = 0;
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
      storage: chrome.storage, permissions: chrome.permissions, proxy: chrome.proxy,
      runtime: { connectNative: () => port },
    });
    const status = await popup({ action: "connect", alias: "Tab QA", tabsEnabled: true });
    check(status.state === "connecting" && profile, "Bridge connection failed");
    receive({ type: "ready", session: 1 });
    async function send(kind, args, expected) {
      let timer;
      const result = await new Promise((resolve, reject) => {
        timer = setTimeout(() => reject(Error(kind + " timeout")), 8000);
        reply = resolve;
        receive({ type: "command", request: ++request, revision: profile.revision, kind, ...args });
      }).finally(() => clearTimeout(timer));
      check(result.ok === !expected && result.error === expected,
        kind + " returned " + (result.error ?? "ok") + ", expected " + (expected ?? "ok"));
      return profile;
    }
    return async (kind, args, expected) => {
      // Pick up asynchronous browser changes before issuing a single write.
      await send("refresh");
      return send(kind, args, expected);
    };
  }

  chrome.runtime.onInstalled.addListener(async () => {
    const owned = new Set();
    const report = { ok: false, checks: [] };
    try {
      const tabs = () => chrome.tabs.query({});
      const first = await waitFor(async () => (await tabs()).find(t =>
        t.url === base + "0" || t.pendingUrl === base + "0"), "startup page");
      check((await tabs()).length === 1, "Unexpected startup tabs");
      const { windowId } = first;
      owned.add(windowId);
      // Command-line navigation can remain pending during onInstalled.
      const add = async (i, active = false) =>
        (await chrome.tabs.create({ windowId, active, url: base + i })).id;
      const home = await add(0, true);
      await chrome.tabs.remove(first.id);
      const move = await add(1), pin = await add(2), left = await add(3), right = await add(4);
      const keep = await add(5), copies = [await add(5), await add(5)];
      const close = await add(6), discard = await add(7);
      const loaded = (tab, url) => tab.url === url && !tab.pendingUrl && tab.status === "complete" &&
        tab.title === "Fixture " + url.slice(base.length);
      const before = await waitFor(async () => {
        const all = await tabs();
        return all.length === 10 && all.every(t => t.url.startsWith(base) && loaded(t, t.url)) && all;
      }, "fixture pages");
      const command = await connect();
      const select = (...tabIds) => ({ windowId, tabIds });
      const get = id => chrome.tabs.get(id);
      const ticket = (profile, kind, count) => {
        const row = profile.organizer.history[0];
        check(row?.kind === kind && row.status === "done" && row.requested === count &&
          row.completed === count && row.expiresAt > Date.now(), kind + " history");
        return { entryId: row.id };
      };

      await command("activateTab", select(move));
      check((await get(move)).active && !(await get(home)).active, "Wrong selection");
      await command("activateTab", select(home));
      await command("newWindow");
      const other = await waitFor(async () => (await tabs()).find(t =>
        t.windowId !== windowId && t.url === "about:blank" && t.status === "complete"), "new window");
      owned.add(other.windowId);
      await command("moveTab", { ...select(move), targetWindowId: other.windowId });
      check((await get(move)).windowId === other.windowId && (await get(home)).active, "Move failed");
      report.checks.push("activateTab", "newWindow", "moveTab");

      await command("pinTab", select(pin));
      check((await get(pin)).pinned, "Pin failed");
      await command("closeTab", select(pin), "protected");
      await command("unpinTab", select(pin));
      check(!(await get(pin)).pinned, "Unpin failed");
      const protectedProfile = await command("protectPage", select(pin));
      const rule = protectedProfile.organizer.rules[0];
      check(rule?.scope === "page", "Missing protection rule");
      await command("closeTab", select(pin), "protected");
      await command("discardTab", select(pin), "protected");
      const removed = await command("removeRule", { entryId: rule.id });
      check(!removed.organizer.rules.length && !removed.organizer.history.length &&
        !(await get(pin)).discarded, "Unexpected changes after protected actions");
      report.checks.push("pinTab", "pinned close blocked", "unpinTab", "page protection", "removeRule");

      const name = "Tab QA";
      const grouped = await command("groupTabs", { ...select(left, right), name });
      const groups = await chrome.tabGroups.query({});
      check(groups.length === 1 && groups[0].title === name && groups[0].windowId === windowId,
        "Group name or window");
      const members = await chrome.tabs.query({ groupId: groups[0].id });
      check(members.length === 2 && members.every(t => [left, right].includes(t.id)), "Group members");
      await command("restore", ticket(grouped, "groupTabs", 2));
      check(!(await chrome.tabGroups.query({})).length, "Group survived restore");
      report.checks.push("groupTabs", "ungroup");

      const deduped = await command("closeDuplicates", { ...select(...copies), keepTabId: keep });
      ticket(deduped, "closeDuplicates", 2);
      const remaining = (await tabs()).filter(t => t.url === base + "5");
      check(remaining.length === 1 && remaining[0].id === keep, "Wrong duplicate retained");
      report.checks.push("closeDuplicates");

      const closed = await command("closeTab", select(close));
      check(!(await tabs()).some(t => t.id === close || t.url === base + "6"), "Close failed");
      const reopen = ticket(closed, "closeTab", 1);
      await command("restore", reopen);
      const restored = await waitFor(async () => (await tabs()).find(t =>
        t.windowId === windowId && t.id !== close && !t.active && loaded(t, base + "6")), "reopened page");
      await command("restore", reopen, "expired");
      report.checks.push("closeTab", "reopen", "ticket reuse blocked");

      const discarded = await command("discardTab", select(discard));
      check((await get(discard)).discarded, "Discard failed");
      await command("restore", ticket(discarded, "discardTab", 1));
      await waitFor(async () => {
        const tab = await get(discard);
        return !tab.active && !tab.discarded && loaded(tab, base + "7");
      }, "reloaded page");
      report.checks.push("discardTab", "reload");

      const after = await tabs();
      check(after.length === 9 && after.some(t => t.id === other.id && t.url === "about:blank") &&
        before.filter(t => !copies.includes(t.id)).every(t => after.some(live =>
          live.id === (t.id === close ? restored.id : t.id) && live.url === t.url &&
          live.windowId === (t.id === move ? other.windowId : windowId) && live.groupId === -1 &&
          !live.pinned && !live.discarded)), "Unexpected final tabs");
      const { organizationHistory: history } = await chrome.storage.local.get("organizationHistory");
      check(history.length === 4 && history.map(h => h.kind + "/" + h.status).join() ===
        "discardTab/restored,closeTab/restored,closeDuplicates/done,groupTabs/restored", "Saved history");
      report.checks.push("final tabs", "saved history");
      report.ok = true;
    } catch {
      report.failure = "tab actions";
    } finally {
      try {
        await fetch(base + "report", { method: "POST", body: JSON.stringify(report) });
      } finally {
        for (const id of [...owned].reverse()) await chrome.windows.remove(id).catch(() => {});
      }
    }
  });
}

await runFixture(async () => {
  const [browserPath, source] = process.argv.slice(2);
  if (process.platform !== "win32" || !source || !browserPath) {
    throw new FixtureError("Expected Windows, chrome-win64/chrome.exe and a chrome-extension directory");
  }
  const chrome = await realpath(browserPath);
  if (!/[\\/]chrome-win64[\\/]chrome\.exe$/i.test(chrome)) throw new FixtureError("Expected Chrome for Testing");
  const manifest = JSON.parse(await readFile(join(source, "manifest.json"), "utf8"));
  const path = "/" + crypto.randomUUID() + "/";
  let browser, report, timer;
  const server = createServer(async (req, res) => {
    if (!req.url.startsWith(path)) return res.writeHead(404).end();
    const key = req.url.slice(path.length);
    if (req.method === "GET" && /^[0-7]$/.test(key)) {
      return res.writeHead(200, { "Content-Type": "text/html", "Cache-Control": "no-store" })
        .end('<!doctype html><link rel="icon" href="data:,"><title>Fixture ' + key + '</title>');
    }
    if (key !== "report" || req.method !== "POST") return res.writeHead(404).end();
    try {
      let body = "";
      for await (const part of req) {
        body += part;
        if (body.length > 4096) return res.writeHead(413).end();
      }
      report = readReport(body, { tabActions: true });
      res.writeHead(204).end();
    } catch { res.writeHead(400).end(); }
  });
  // Deny any proxy requests outside the loopback fixture, including numeric hosts.
  server.on("connect", (_, socket) => socket.destroy());
  const parent = await realpath(tmpdir());
  const root = await mkdtemp(join(parent, "LapraShift-tabs-"));
  const created = await lstat(root, { bigint: true });
  try {
    server.listen(0, "127.0.0.1");
    await once(server, "listening");
    const origin = "http://127.0.0.1:" + server.address().port;
    const extension = join(root, "extension");
    await mkdir(extension);
    for (const file of ["bridge.mjs", "profile.mjs", "protection.mjs", "recovery.mjs"]) {
      await writeFile(join(extension, file), await readFile(join(source, file)), { flag: "wx" });
    }
    manifest.permissions = ["storage", "proxy", "tabs", "tabGroups"];
    delete manifest.optional_permissions;
    delete manifest.action;
    manifest.host_permissions = ["http://127.0.0.1/*"];
    manifest.background.service_worker = "test.mjs";
    manifest.content_security_policy.extension_pages =
      "script-src 'self'; object-src 'none'; connect-src " + origin + "; base-uri 'none'";
    await writeFile(join(extension, "manifest.json"), JSON.stringify(manifest));
    await writeFile(join(extension, "test.mjs"), 'import { createBridge } from "./bridge.mjs";\n(' +
      install.toString() + ")(createBridge, " + JSON.stringify(origin + path) + ");\n");
    browser = spawn(chrome, [
      "--headless=new", "--no-first-run", "--no-default-browser-check", "--disable-background-mode",
      "--disable-background-networking", "--disable-component-update", "--disable-sync", "--disable-quic",
      "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1", "--proxy-server=" + origin,
      "--user-data-dir=" + join(root, "data"), "--disable-extensions-except=" + extension,
      "--load-extension=" + extension, origin + path + "0",
    ], { windowsHide: true, stdio: "ignore" });
    const [exit] = await Promise.race([
      once(browser, "exit"),
      new Promise((_, reject) => {
        timer = setTimeout(() => reject(new FixtureError(report?.failure ?? "Tab fixture timed out")), 60_000);
      }),
    ]);
    console.log(JSON.stringify({ exit, report }));
    if (exit !== 0 || !report?.ok) process.exitCode = 1;
  } finally {
    clearTimeout(timer);
    server.close();
    server.closeAllConnections();
    if (browser?.pid && browser.exitCode === null && !browser.signalCode) {
      const exited = once(browser, "exit");
      browser.kill();
      await exited;
    }
    const current = await lstat(root, { bigint: true });
    if (dirname(root) !== parent || !/^LapraShift-tabs-[a-zA-Z0-9]{6}$/.test(basename(root)) ||
        !current.isDirectory() || current.isSymbolicLink() || current.ino !== created.ino ||
        current.dev !== created.dev || await realpath(root) !== root) throw new FixtureError("Unexpected test folder");
    await rm(root, { recursive: true, force: true, maxRetries: 8, retryDelay: 200 });
  }
});
