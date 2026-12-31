import assert from "node:assert/strict";
import { createHash, createPublicKey } from "node:crypto";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { setImmediate, setTimeout } from "node:timers/promises";
import { createBridge } from "../chrome-extension/bridge.mjs";
import { readProxy, validName } from "../chrome-extension/profile.mjs";

async function json(file) {
  return JSON.parse(await readFile(new URL(file, import.meta.url), "utf8"));
}

const registration = await json("../desktop/src-tauri/laprashift-chrome.json");

function chromeVersion(version) {
  // Chrome treats a missing fourth component as zero. Keep 0.4.0 above every RC.
  if (version === "0.4.0") return "0.4.0.65535";
  return version.replace(/-(preview|rc)\.(\d+)$/, (_, stage, n) => {
    const number = Number(n);
    assert.ok(number > 0 && number <= (stage === "preview" ? 10 : 65524), version);
    return "." + (number + (stage === "rc" ? 10 : 0));
  });
}

test("Chrome versions increase from previews through RCs, stable and the next patch", () => {
  let previous = [0, 0, 0, 0];
  for (const [release, expected] of [
    ["0.4.0-preview.9", "0.4.0.9"],
    ["0.4.0-preview.10", "0.4.0.10"],
    ["0.4.0-rc.1", "0.4.0.11"],
    ["0.4.0-rc.4", "0.4.0.14"],
    ["0.4.0-rc.5", "0.4.0.15"],
    ["0.4.0-rc.6", "0.4.0.16"],
    ["0.4.0-rc.7", "0.4.0.17"],
    ["0.4.0-rc.8", "0.4.0.18"],
    ["0.4.0-rc.9", "0.4.0.19"],
    ["0.4.0-rc.65524", "0.4.0.65534"],
    ["0.4.0", "0.4.0.65535"],
    ["0.4.1", "0.4.1"],
  ]) {
    const version = chromeVersion(release);
    assert.equal(version, expected);
    const parts = version.split(".").map(Number);
    if (parts.length === 3) parts.push(0);
    const first = parts.findIndex((part, i) => part !== previous[i]);
    assert.ok(parts[first] > previous[first], release);
    previous = parts;
  }
  assert.throws(() => chromeVersion("0.4.0-preview.11"), /preview\.11/);
  assert.throws(() => chromeVersion("0.4.0-rc.65525"), /rc\.65525/);
});

test("manifest key, registered native origin and permission boundaries agree", async () => {
  const manifest = await json("../chrome-extension/manifest.json");
  const desktop = await json("../desktop/package.json");
  const encoded = Buffer.from(manifest.key, "base64");
  const publicKey = createPublicKey({ key: encoded, format: "der", type: "spki" });
  assert.ok(publicKey.export({ format: "der", type: "spki" }).equals(encoded),
    "The extension ID must use only the DER-encoded public key");
  const digest = createHash("sha256").update(encoded).digest("hex");
  const id = digest.slice(0, 32).replace(/./g, h => String.fromCharCode(97 + parseInt(h, 16)));
  assert.deepEqual(registration.allowed_origins, ["chrome-extension://" + id + "/"]);
  assert.equal(manifest.manifest_version, 3);
  assert.equal(manifest.version, chromeVersion(desktop.version));
  assert.equal(manifest.version_name, desktop.version);
  assert.equal(manifest.incognito, "not_allowed");
  assert.deepEqual(manifest.permissions.sort(), ["nativeMessaging", "proxy", "storage"]);
  assert.deepEqual(manifest.optional_permissions.sort(), ["tabGroups", "tabs"]);
  for (const field of ["content_scripts", "host_permissions", "optional_host_permissions", "externally_connectable"]) {
    assert.equal(manifest[field], undefined);
  }
});

function event() {
  const handlers = new Set();
  return {
    addListener: handler => handlers.add(handler),
    removeListener: handler => handlers.delete(handler),
    fire: (...args) => handlers.forEach(handler => handler(...args)),
  };
}

function page(id, extra = {}) {
  return {
    id, windowId: 2, incognito: false, active: false, pinned: false, discarded: false,
    audible: false, autoDiscardable: true, groupId: -1, status: "complete",
    title: "文档", url: "https://docs.example/path?private=example#section", ...extra,
  };
}

function fixture(t) {
  const local = {};
  const frames = [];
  const actions = [];
  const ports = [];
  let nextGroup = 7;
  const windows = [
    { type: "normal", incognito: false, id: 2, focused: true, tabs: [page(3, { active: true }), page(4)] },
    { type: "normal", incognito: false, id: 1, focused: false, tabs: [page(5, { windowId: 1, active: true })] },
  ];
  const settings = {
    value: { mode: "system" },
    levelOfControl: "controllable_by_this_extension",
    onChange: event(),
    get: async options => {
      assert.deepEqual(options, { incognito: false });
      return { value: settings.value, levelOfControl: settings.levelOfControl };
    },
    set: async options => {
      actions.push(["set", options]);
      settings.value = options.value;
      settings.levelOfControl = "controlled_by_this_extension";
    },
    clear: async options => {
      actions.push(["clear", options]);
      settings.value = { mode: "system" };
      settings.levelOfControl = "controllable_by_this_extension";
    },
  };
  const record = name => async (...args) => actions.push([name, ...args]);
  const api = {
    storage: { local: { get: async () => ({ ...local }), set: async data => Object.assign(local, data) } },
    proxy: { settings },
    permissions: {
      granted: true,
      contains: async () => api.permissions.granted,
      remove: async () => { api.permissions.granted = false; return true; },
      onRemoved: event(),
    },
    windows: {
      getAll: async options => {
        assert.deepEqual(options, { populate: true, windowTypes: ["normal"] });
        return [...windows];
      },
      create: record("create"), update: record("focus"),
      onFocusChanged: event(), onCreated: event(), onRemoved: event(),
    },
    tabs: {
      update: record("update"), move: record("move"), remove: record("remove"),
      group: async options => {
        const id = nextGroup++;
        actions.push(["group", options]);
        const window = windows.find(w => w.id === options.createProperties.windowId);
        for (const tab of window.tabs) if (options.tabIds.includes(tab.id)) tab.groupId = id;
        return id;
      },
      discard: async id => {
        actions.push(["discard", id]);
        windows.flatMap(w => w.tabs).find(t => t.id === id).discarded = true;
        return { id, discarded: true };
      },
      onUpdated: event(), onCreated: event(), onRemoved: event(), onActivated: event(),
      onMoved: event(), onAttached: event(), onDetached: event(), onReplaced: event(),
    },
    tabGroups: {
      update: async (id, options) => {
        actions.push(["name", id, options]);
        return { id, windowId: 2, ...options };
      },
    },
    runtime: {
      connectNative: host => {
        assert.equal(host, registration.name);
        const port = {
          onMessage: event(), onDisconnect: event(),
          disconnect: () => { port.closed = true; },
          postMessage: frame => frames.push(structuredClone(frame)),
        };
        ports.push(port);
        return port;
      },
    },
  };
  const popup = createBridge(api);
  const status = () => popup({ action: "status" });
  const disconnect = () => popup({ action: "disconnect" });
  t.after(disconnect);
  const send = frame => ports.at(-1).onMessage.fire(frame);
  const profile = () => frames.findLast(frame => frame.type === "snapshot").profile;
  const connect = async (tabsEnabled = true) => {
    const result = await popup({ action: "connect", alias: " 工作 ", tabsEnabled });
    assert.equal(result.state, "connecting", JSON.stringify(result));
    send({ type: "ready", session: 1 });
    await setImmediate();
    assert.equal((await status()).state, "connected");
  };
  let request = 0;
  const command = async (kind, options = {}, failure) => {
    const revision = profile().revision;
    send({ type: "command", kind, request: ++request, revision, ...options });
    await setImmediate();
    // A profile with exact protection rules performs asynchronous Web Crypto matching.
    for (let i = 0; i < 300 && frames.at(-1)?.request !== request; i++) await setTimeout(3);
    assert.equal(frames.at(-2).type, "snapshot");
    assert.equal(frames.at(-2).request, request);
    const expected = { type: "result", request, ok: !failure };
    if (failure) expected.error = failure;
    assert.deepEqual(frames.at(-1), expected);
  };
  return {
    api, local, ports, windows, tabs: windows[0].tabs, settings, actions, frames,
    connect, command, disconnect, popup, profile, send, status,
  };
}

test("only an explicit connection with a valid alias creates a native port, identity survives reconnect", async t => {
  const f = fixture(t);
  assert.equal((await f.status()).state, "offline");
  assert.equal(validName("🐋".repeat(24)), true);
  for (const alias of ["", "  ", "长".repeat(25), "a\nb", "a\u202eb"]) {
    assert.equal((await f.popup({ action: "connect", alias, tabsEnabled: true })).error, "alias");
  }
  assert.deepEqual(f.ports, []);
  await f.connect();
  const { id, alias } = f.profile();
  assert.equal(alias, "工作");
  assert.match(id, /^[0-9a-f-]{36}$/);
  assert.deepEqual(f.local, { profileId: id, alias });
  await f.disconnect();
  assert.equal(f.ports[0].closed, true);
  await f.connect();
  assert.equal(f.profile().id, id);
  f.ports[0].onDisconnect.fire();
  assert.equal((await f.status()).state, "connected");
  f.ports[1].onDisconnect.fire();
  assert.equal((await f.status()).state, "offline");
  assert.equal(f.ports.length, 2);
  assert.deepEqual(f.actions, []);
});

test("missing tab access never opens a port and a timed-out host cannot affect a manual reconnect", async t => {
  const f = fixture(t);
  t.mock.timers.enable({ apis: ["setTimeout"] });
  f.api.permissions.granted = false;
  const request = { action: "connect", alias: "工作", tabsEnabled: true };
  const denied = await f.popup(request);
  assert.equal(denied.state, "offline");
  assert.equal(denied.notice, "permission");
  assert.equal(f.ports.length, 0);

  f.api.permissions.granted = true;
  assert.equal((await f.popup(request)).state, "connecting");
  const old = f.ports[0];
  const id = f.profile().id;
  t.mock.timers.tick(8000);
  assert.equal(old.closed, true);
  assert.equal((await f.status()).notice, "offline");
  assert.equal(f.ports.length, 1);
  await f.connect(false);
  old.onMessage.fire({ type: "ready", session: 1 });
  old.onMessage.fire({ type: "command", request: 1, revision: 1, kind: "newWindow" });
  old.onDisconnect.fire();
  t.mock.timers.tick(8000);
  await setImmediate();
  assert.equal((await f.status()).state, "connected");
  assert.equal(f.profile().id, id);
  assert.equal(f.profile().tabsEnabled, false);
  assert.equal(f.api.permissions.granted, false);
  assert.equal(f.ports.length, 2);
  assert.deepEqual(f.actions, []);
});

test("ordinary windows only, safe titles, hostnames only, no paths, parameters or credentials", async t => {
  const f = fixture(t);
  f.windows.push(
    { id: 8, type: "normal", incognito: true, tabs: [page(7)] },
    { id: 9, type: "popup", incognito: false, tabs: [page(8)] },
  );
  const synthetic = new URL("https://docs.example/path");
  synthetic.username = "fixture-user";
  synthetic.password = "fixture-2";
  const titleWithUserInfo = synthetic.href;
  synthetic.port = "8900";
  f.tabs.push(
    page(6, { title: "private", url: "chrome://settings" }),
    page(7, { title: "测试\n" + "🦉".repeat(140) }),
    page(8, { title: titleWithUserInfo, url: synthetic.href }),
  );
  await f.connect();
  const { windows, tabsEnabled } = f.profile();
  assert.equal(tabsEnabled, true);
  assert.deepEqual(windows.map(w => w.id), [1, 2]);
  assert.doesNotMatch(JSON.stringify(f.frames), /fixture-|private|path|section|settings|:8900/);
  const tabs = windows[1].tabs;
  assert.equal(tabs[2].host, "");
  assert.equal(tabs[2].canClose, false);
  assert.equal([...tabs[3].title].length, 120);
  assert.equal(tabs[4].host, "docs.example");
  assert.equal(tabs[4].title, "docs.example");
  await f.command("focusWindow", { windowId: 8 }, "stale");
  assert.deepEqual(f.actions, []);
});

test("duplicate markers use exact original HTTP(S) addresses within each window and expose only tab IDs", async t => {
  const f = fixture(t);
  const url = f.tabs[0].url;
  const different = [
    url.replace("https:", "http:"), url.replace("/path", "/other"), url.replace("=example", "=another"),
    url.replace("#section", "#another"), url.replace("/path", ":443/path"), url + "/",
    "chrome://settings", "chrome://settings", "file:///private", "file:///private",
  ];
  f.tabs.push(page(0), ...different.map((url, i) => page(10 + i, { url })),
    page(27, { url: "http://example.org/" }), page(26, { url: "http://example.org/" }));
  await f.connect();
  const { windows } = f.profile();
  assert.equal(windows[0].tabs[0].duplicateOf, null);
  assert.deepEqual(windows[1].tabs.map(tab => tab.duplicateOf),
    [0, 0, 0, ...different.map(() => null), 26, 26]);
  assert.deepEqual(Object.keys(windows[1].tabs[0]).sort(), [
    "active", "audible", "canClose", "canDiscard", "discarded", "duplicateOf", "grouped", "host",
    "id", "lastAccessed", "loading", "pageRuleId", "pinned", "protection", "title",
  ]);
  assert.doesNotMatch(JSON.stringify([f.frames, f.local]), /private|another|path|section|settings|:443|privateState/);
  assert.deepEqual(f.actions, []);
});

test("only valid inactive access times are sent, truncated to stable integer milliseconds", async t => {
  const f = fixture(t);
  const now = 1_800_000_000_000;
  t.mock.method(Date, "now", () => now);
  f.tabs[0].lastAccessed = now;
  f.tabs[1].lastAccessed = now - 1000.75;
  const invalid = [undefined, null, "1", 0, -1, 0.5, NaN, Infinity, now + 0.5];
  f.tabs.push(...invalid.map((lastAccessed, i) => page(10 + i, { lastAccessed })));
  await f.connect();
  const { windows, revision } = f.profile();
  assert.deepEqual(windows[1].tabs.map(tab => tab.lastAccessed), [null, now - 1001, ...invalid.map(() => null)]);
  f.tabs[0].lastAccessed -= 100;
  f.tabs[1].lastAccessed -= 0.1;
  await f.command("refresh");
  assert.equal(f.profile().revision, revision);
  f.tabs[1].lastAccessed = now;
  await f.command("refresh");
  assert.ok(f.profile().revision > revision);
  assert.equal(f.profile().windows[1].tabs[1].lastAccessed, now);
});

test("window-only mode excludes titles and URLs and rejects all tab actions", async t => {
  const f = fixture(t);
  Object.defineProperty(f.tabs[0], "url", { get: () => assert.fail("URL read") });
  Object.defineProperty(f.tabs[0], "title", { get: () => assert.fail("title read") });
  Object.defineProperty(f.tabs[0], "lastAccessed", { get: () => assert.fail("last access read") });
  await f.connect(false);
  assert.equal(f.api.permissions.granted, false);
  assert.equal(f.profile().tabsEnabled, false);
  assert.deepEqual(f.profile().windows.map(w => w.tabs), [[], []]);
  for (const kind of ["closeTab", "classifyTabs", "closeDuplicates", "discardIdle"]) {
    await f.command(kind, { windowId: 2, tabIds: [4] }, "blocked");
  }
  assert.deepEqual(f.actions, []);
  await f.command("focusWindow", { windowId: 2 });
  await f.command("newWindow");
  assert.deepEqual(f.actions, [
    ["focus", 2, { focused: true }],
    ["create", { type: "normal", incognito: false, url: "about:blank" }],
  ]);
});

test("window-only mode revokes either optional permission left over by itself", async t => {
  const f = fixture(t);
  for (const retained of ["tabs", "tabGroups"]) {
    const grants = new Set([retained]);
    f.api.permissions.contains = async ({ permissions }) => permissions.every(p => grants.has(p));
    f.api.permissions.remove = async ({ permissions }) => {
      assert.deepEqual(permissions, [retained]);
      return grants.delete(retained);
    };
    await f.connect(false);
    assert.equal(grants.size, 0);
    await f.disconnect();
  }
});

test("window-only mode revokes access before identity storage and verifies removal", async t => {
  const f = fixture(t);
  const request = { action: "connect", alias: "QA", tabsEnabled: false };
  f.api.storage.local.set = async () => { throw new Error("disk"); };
  const result = await f.popup(request);
  assert.equal(f.api.permissions.granted, false);
  assert.equal(result.tabsEnabled, false);
  assert.equal(result.state, "offline");
  f.api.permissions.granted = true;
  f.api.permissions.remove = async () => true;
  const retained = await f.popup(request);
  assert.equal(retained.notice, "permission");
  assert.equal(retained.tabsEnabled, true);
  assert.equal(retained.tabAccess, "granted");
  assert.deepEqual(f.ports, []);
});

test("popup reports actual Chrome grants independently of session mode and native host errors", async t => {
  const f = fixture(t);
  await f.connect();
  f.ports.at(-1).onDisconnect.fire();
  for (const [names, access] of [
    [[], "none"], [["tabs"], "partial"], [["tabGroups"], "partial"],
    [["tabs", "tabGroups"], "granted"], [null, "unknown"],
  ]) {
    f.api.permissions.contains = async ({ permissions }) => permissions.every(name => names.includes(name));
    const status = await f.status();
    assert.equal(status.state, "offline");
    assert.equal(status.notice, "offline");
    assert.equal(status.tabAccess, access);
  }
});

test("window-only startup waits for late permission removal before opening the native port", async t => {
  for (const outcome of ["denied", "cancelled", "removed"]) {
    const f = fixture(t);
    const added = f.api.permissions.onAdded = event();
    f.api.permissions.granted = false;
    const windows = Promise.withResolvers();
    const removal = Promise.withResolvers();
    f.api.windows.getAll = () => windows.promise;
    f.api.permissions.remove = () => removal.promise;
    const connect = f.popup({ action: "connect", alias: "QA", tabsEnabled: false });
    await setImmediate();
    f.api.permissions.granted = true;
    added.fire({ permissions: ["tabs", "tabGroups"] });
    windows.resolve(f.windows);
    await setImmediate();
    assert.equal(f.ports.length, 0);
    assert.deepEqual(f.frames, []);
    if (outcome === "cancelled") {
      await f.disconnect();
      assert.equal((await connect).state, "offline");
    }
    f.api.permissions.granted = outcome === "denied";
    removal.resolve(!f.api.permissions.granted);
    const result = await connect;
    await setImmediate();
    assert.equal(f.ports.length, outcome === "removed" ? 1 : 0);
    if (outcome === "denied") assert.equal(result.notice, "permission");
  }
});

test("partial optional permissions keep their warning after a successful proxy release", async t => {
  const f = fixture(t);
  for (const retained of ["tabs", "tabGroups"]) {
    f.api.permissions.contains = async ({ permissions }) => permissions.every(p => p === retained);
    f.settings.levelOfControl = "controlled_by_this_extension";
    assert.equal((await f.status()).notice, "permission");
    const result = await f.popup({ action: "release" });
    assert.equal(result.proxy.control, "available");
    assert.equal(result.notice, "permission");
    assert.equal((await f.status()).notice, "permission");
  }
});

test("missing popup metadata cannot prevent disconnect or offline proxy release", async t => {
  const f = fixture(t);
  await f.connect();
  await f.command("setProxy", { mode: "direct" });
  const fail = async () => { throw new Error("private"); };
  f.api.storage.local.get = f.api.permissions.contains = fail;
  assert.equal((await f.status()).state, "connected");
  const offline = await f.disconnect();
  assert.equal(offline.state, "offline");
  assert.equal(offline.proxy.control, "ours");
  assert.ok(offline.notice);
  assert.doesNotMatch(JSON.stringify(offline), /private/);
  assert.equal((await f.popup({ action: "release" })).proxy.control, "available");
  f.settings.get = fail;
  assert.equal((await f.status()).state, "offline");
});

test("stalled popup metadata never hides the available proxy controls for a whole poll", async t => {
  const f = fixture(t);
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const get = f.api.storage.local.get;
  const contains = f.api.permissions.contains;
  const pending = Promise.withResolvers();
  f.api.storage.local.get = f.api.permissions.contains = () => pending.promise;
  f.settings.levelOfControl = "controlled_by_other_extensions";
  const status = f.status();
  await setImmediate();
  t.mock.timers.tick(1000);
  const result = await status;
  assert.equal(result.state, "offline");
  assert.equal(result.proxy.control, "other");
  assert.equal(result.notice, "permission");
  f.api.storage.local.get = get;
  f.api.permissions.contains = contains;
  pending.resolve({ alias: "Old" });
  await f.connect();
  assert.equal((await f.status()).alias, "工作");
});

test("cancelling an issued identity write preserves the same profile ID on reconnect", async t => {
  const f = fixture(t);
  const pending = Promise.withResolvers();
  const set = f.api.storage.local.set;
  let firstId;
  f.api.storage.local.set = async data => {
    firstId = data.profileId;
    await pending.promise;
    return set(data);
  };
  const old = f.popup({ action: "connect", alias: "Old", tabsEnabled: true });
  await setImmediate();
  assert.ok(firstId);
  assert.equal((await f.disconnect()).state, "offline");
  assert.equal((await old).state, "offline");
  f.api.storage.local.set = set;
  const retry = f.connect();
  await setImmediate();
  assert.equal(f.ports.length, 0);
  pending.resolve();
  await retry;
  assert.equal(f.ports.length, 1);
  assert.deepEqual(f.local, { alias: "工作", profileId: firstId });
});

test("connection setup times out before opening a port and ignores late reads after reconnect", async t => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  for (const [key, tabsEnabled] of [["getAll", true], ["get", true], ["contains", false]]) {
    const f = fixture(t);
    const source = { getAll: f.api.windows, get: f.api.storage.local, contains: f.api.permissions }[key];
    const read = source[key];
    const pending = Promise.withResolvers();
    source[key] = (...args) => {
      source[key] = read;
      return pending.promise.then(() => read(...args));
    };
    const old = f.popup({ action: "connect", alias: "Old", tabsEnabled });
    await setImmediate();
    assert.equal((await f.status()).state, "connecting");
    t.mock.timers.tick(8000);
    await setImmediate();
    assert.equal((await f.status()).state, "offline");
    assert.equal((await old).state, "offline");
    await f.connect();
    pending.resolve();
    await setImmediate();
    assert.equal(f.local.alias, "工作");
    assert.equal(f.ports.length, 1);
    assert.equal(f.api.permissions.granted, true);
    assert.equal((await f.status()).state, "connected");
    await f.disconnect();
  }
});

test("window or tab overflow rejects the entire snapshot, including in window-only mode", async t => {
  const f = fixture(t);
  f.windows.push(...Array.from({ length: 31 }, (_, i) => ({ ...f.windows[0], id: i + 10, tabs: [] })));
  const options = { action: "connect", alias: "工作", tabsEnabled: false };
  assert.equal((await f.popup(options)).notice, "limit");
  f.windows.splice(2);
  f.tabs.push(...Array.from({ length: 498 }, (_, i) => page(100 + i)));
  assert.equal((await f.popup(options)).notice, "limit");
  assert.deepEqual(f.ports, []);
  f.tabs.pop();
  await f.connect(false);
  await f.command("newWindow", {}, "unavailable");
  f.tabs.push(page(800));
  f.send({ type: "command", kind: "refresh", request: 2, revision: 1 });
  await setImmediate();
  assert.equal((await f.status()).notice, "limit");
  assert.equal(f.ports[0].closed, true);
  assert.equal(f.frames.filter(x => x.type === "snapshot").length, 2);
});

test("revision survives unchanged refresh, but detects hidden navigation, reloads and window changes", async t => {
  const f = fixture(t);
  await f.connect();
  const revision = f.profile().revision;
  f.windows.reverse();
  await f.command("refresh");
  assert.equal(f.profile().revision, revision);
  const proxy = { mode: "local", port: 10808 };
  f.tabs[1].url += "2";
  await f.command("setProxy", proxy, "stale");
  assert.ok(f.profile().revision > revision);
  f.api.tabs.onUpdated.fire(4, { status: "loading" });
  await f.command("closeTab", { windowId: 2, tabIds: [4] }, "stale");
  f.windows.pop();
  await f.command("setProxy", proxy, "stale");
  assert.deepEqual(f.actions, []);
});

test("proxy changes use only regular_only and loopback HTTP, with readback and offline release", async t => {
  const f = fixture(t);
  await f.connect();
  for (const port of [0, "1", 65536, 1.5]) await f.command("setProxy", { mode: "local", port }, "invalid");
  await f.command("setProxy", { mode: "direct", port: 80 }, "invalid");
  await f.command("setProxy", { mode: "direct" });
  await f.command("setProxy", { mode: "local", port: 10808 });
  assert.deepEqual(f.profile().proxy, { mode: "local", port: 10808, control: "ours" });
  await f.disconnect();
  assert.equal(f.actions.length, 2);
  const result = await f.popup({ action: "release" });
  assert.equal(result.proxy.control, "available");
  assert.equal(result.state, "offline");
  assert.deepEqual(f.actions, [
    ["set", { scope: "regular_only", value: { mode: "direct" } }],
    ["set", { scope: "regular_only", value: { mode: "fixed_servers", rules: {
      singleProxy: { scheme: "http", host: "127.0.0.1", port: 10808 },
    } } }],
    ["clear", { scope: "regular_only" }],
  ]);
});

test("other extensions and policy win, external proxy details are not shared, failed readback is explicit", async t => {
  const f = fixture(t);
  f.settings.value = { mode: "pac_script", pacScript: { url: "https://private.example/pac" } };
  f.settings.levelOfControl = "controlled_by_other_extensions";
  assert.deepEqual(await readProxy(f.api), { mode: "external", control: "other", port: null });
  await f.connect();
  await f.command("setProxy", { mode: "direct" }, "blocked");
  f.settings.levelOfControl = "not_controllable";
  await f.command("refresh");
  await f.command("setProxy", { mode: "release" }, "blocked");
  assert.deepEqual(f.actions, []);
  f.settings.levelOfControl = "controllable_by_this_extension";
  f.settings.set = async () => {};
  await f.command("refresh");
  await f.command("setProxy", { mode: "direct" }, "verify");
  assert.doesNotMatch(JSON.stringify(f.frames), /private/);
});

test("offline release clears only our masked proxy so it cannot return when the other extension leaves", async t => {
  const f = fixture(t);
  await f.connect(false);
  await f.command("setProxy", { mode: "local", port: 10808 });
  // A higher-priority extension hides our setting without removing it.
  const other = { levelOfControl: "controlled_by_other_extensions", value: { mode: "direct" } };
  const get = f.settings.get;
  f.settings.get = async () => other;
  await f.command("refresh");
  await f.command("setProxy", { mode: "direct" }, "blocked");
  await f.command("setProxy", { mode: "release" }, "blocked");
  f.ports[0].onDisconnect.fire();
  const released = await f.popup({ action: "release" });
  assert.equal(released.state, "offline");
  assert.equal(released.notice, "released");
  assert.deepEqual(released.proxy, { mode: "direct", port: null, control: "other" });
  assert.deepEqual(f.actions.slice(1), [["clear", { scope: "regular_only" }]]);
  f.settings.get = get;
  assert.deepEqual((await f.status()).proxy, { mode: "system", control: "available", port: null });
  f.settings.levelOfControl = "not_controllable";
  assert.deepEqual(await f.popup({ action: "release" }), { error: "blocked" });
  assert.equal(f.actions.length, 2);
});

test("proxy changes during window capture are rechecked even without a settings event", async t => {
  for (const change of ["takeover", "value", "external"]) {
    const f = fixture(t);
    if (change === "external") f.settings.value = { mode: "pac_script", pacScript: { url: "https://private.example/a" } };
    await f.connect();
    const pending = Promise.withResolvers();
    const get = f.api.windows.getAll;
    f.api.windows.getAll = () => pending.promise;
    const command = f.command("setProxy", { mode: "local", port: 10808 }, change === "takeover" ? "blocked" : "stale");
    await setImmediate();
    if (change === "takeover") f.settings.levelOfControl = "controlled_by_other_extensions";
    if (change === "value") f.settings.value = { mode: "direct" };
    if (change === "external") f.settings.value = { mode: "pac_script", pacScript: { url: "https://private.example/b" } };
    f.api.windows.getAll = get;
    pending.resolve(f.windows);
    await command;
    assert.deepEqual(f.actions, []);
    assert.doesNotMatch(JSON.stringify(f.frames), /private/);
  }
});

test("a disconnected command cannot write after its final proxy read", async t => {
  const f = fixture(t);
  await f.connect();
  const get = f.settings.get;
  const pending = Promise.withResolvers();
  let reads = 0;
  f.settings.get = options => ++reads === 2 ? pending.promise : get(options);
  f.send({ type: "command", kind: "setProxy", mode: "direct", revision: 1, request: 1 });
  await setImmediate();
  assert.equal(reads, 2);
  await f.disconnect();
  await f.connect();
  pending.resolve(await get({ incognito: false }));
  await setImmediate();
  assert.deepEqual(f.actions, []);
});

test("a takeover during set leaves no pending change under the winning proxy", async t => {
  for (const existing of [null, { mode: "direct" }, { mode: "local", port: 18888 }]) {
    const f = fixture(t);
    await f.connect();
    if (existing) await f.command("setProxy", existing);
    const previous = structuredClone(f.settings.value);
    const before = (await f.status()).proxy;
    const set = f.settings.set;
    const get = f.settings.get;
    f.settings.set = async options => {
      await set(options);
      f.settings.get = async () => ({ levelOfControl: "controlled_by_other_extensions", value: { mode: "direct" } });
    };
    await f.command("setProxy", { mode: "local", port: 10808 }, "verify");
    assert.equal(f.profile().proxy.control, "other");
    assert.deepEqual(f.actions.filter(([action]) => action === "clear"), existing ? [] : [["clear", { scope: "regular_only" }]]);
    f.settings.get = get;
    assert.deepEqual(f.settings.value, previous);
    assert.deepEqual((await f.status()).proxy, before);
  }
});

test("protected or unknown tabs, the final tab, wrong window and multiple tab IDs never close or discard", async t => {
  const f = fixture(t);
  const protectedTabs = [
    { active: true }, { pinned: true }, { audible: true }, { audible: undefined },
    { discarded: true }, { status: "loading" }, { pendingUrl: "https://next.example" },
    { status: undefined }, { url: "file:///example" },
  ];
  f.tabs.push(...protectedTabs.map((options, i) => page(10 + i, options)));
  f.windows[1].tabs[0].active = false;
  await f.connect();
  for (const tab of f.tabs.slice(2)) {
    for (const kind of ["closeTab", "discardTab"]) {
      await f.command(kind, { windowId: 2, tabIds: [tab.id] }, "protected");
    }
  }
  await f.command("closeTab", { windowId: 1, tabIds: [5] }, "protected");
  await f.command("closeTab", { windowId: 1, tabIds: [4] }, "stale");
  await f.command("closeTab", { windowId: 2, tabIds: [3, 4] }, "invalid");
  assert.deepEqual(f.actions, []);
});

test("named groups stay in one window, preserve order and protect previous groups", async t => {
  const f = fixture(t);
  f.tabs.push(page(6, { groupId: 1 }), page(7), page(8));
  await f.connect();
  const command = { windowId: 2, tabIds: [4, 3], name: " 文档 " };
  await f.command("groupTabs", { ...command, tabIds: [3, 5] }, "stale");
  await f.command("groupTabs", { ...command, tabIds: [3, 6] }, "protected");
  await f.command("groupTabs", { ...command, name: "" }, "invalid");
  await f.command("groupTabs", { ...command, tabIds: [3] }, "invalid");
  await f.command("groupTabs", { ...command, tabIds: Array.from({ length: 51 }, (_, i) => i) }, "invalid");
  await f.command("groupTabs", { ...command, tabIds: [3, 3] }, "invalid");
  await f.command("groupTabs", command);
  assert.deepEqual(f.actions, [
    ["group", { tabIds: [3, 4], createProperties: { windowId: 2 } }],
    ["name", 7, { title: "文档" }],
  ]);
  f.api.tabGroups.update = async () => { throw new Error("private Chrome error"); };
  await f.command("groupTabs", { ...command, tabIds: [7, 8] }, "partial");
  assert.doesNotMatch(JSON.stringify(f.frames), /Chrome error/);
  const entry = f.profile().organizer.history[0];
  assert.equal(entry.status, "partial");
  assert.equal(entry.completed, 2);
  assert.ok(entry.expiresAt > Date.now());
  f.api.tabs.ungroup = async ids => {
    for (const tab of f.tabs) if (ids.includes(tab.id)) tab.groupId = -1;
  };
  await f.command("restore", { entryId: entry.id });
  assert.equal(f.profile().organizer.history[0].status, "restored");
});

test("classification groups only the confirmed host in window order and leaves manual grouping available", async t => {
  const f = fixture(t);
  f.tabs.push(page(6, { url: "http://docs.example:8080/other" }), page(7, { url: "https://example/" }));
  await f.connect();
  const options = { windowId: 2, tabIds: [6, 4], name: " 文档 " };
  for (const name of [" ", "长".repeat(25), "a\nb", "a\u202eb"]) {
    await f.command("classifyTabs", { ...options, name }, "invalid");
  }
  for (const tabIds of [[4], [4, 4], Array.from({ length: 51 }, (_, i) => i)]) {
    await f.command("classifyTabs", { ...options, tabIds }, "invalid");
  }
  await f.command("classifyTabs", { ...options, tabIds: [4, 5] }, "stale");
  await f.command("classifyTabs", { ...options, tabIds: [4, 7] }, "protected");
  await f.command("classifyTabs", { ...options, tabIds: [3, 4] }, "protected");
  await f.command("classifyTabs", options);
  await f.command("groupTabs", { ...options, tabIds: [3, 7] });
  assert.deepEqual(f.actions, [
    ["group", { tabIds: [4, 6], createProperties: { windowId: 2 } }], ["name", 7, { title: "文档" }],
    ["group", { tabIds: [3, 7], createProperties: { windowId: 2 } }], ["name", 8, { title: "文档" }],
  ]);
});

test("a member dragged into another group before or during naming never reports grouping success", async t => {
  for (const timing of ["before", "during"]) {
    const f = fixture(t);
    f.tabs.push(page(6), page(7, { groupId: 42 }));
    const owner = timing === "before" ? f.api.tabs : f.api.tabGroups;
    const method = timing === "before" ? "group" : "update";
    const perform = owner[method];
    owner[method] = async (...args) => {
      const result = await perform(...args);
      f.tabs[2].groupId = 42;
      return result;
    };
    await f.connect();
    await f.command("classifyTabs", { windowId: 2, tabIds: [4, 6], name: "资料" },
      timing === "before" ? "partial" : "verify");
    assert.ok(f.profile().windows[1].tabs.slice(1).every(tab => tab.grouped));
    assert.doesNotMatch(JSON.stringify(f.frames), /groupId/);
    assert.deepEqual(f.actions.map(a => a[0]), timing === "before" ? ["group"] : ["group", "name"]);
  }
});

test("a group name must be confirmed for the exact group and window without retry", async t => {
  for (const change of [{ title: "other" }, { windowId: 1 }, { id: 8 }]) {
    const f = fixture(t);
    const update = f.api.tabGroups.update;
    f.api.tabGroups.update = async (...args) => ({ ...await update(...args), ...change });
    await f.connect();
    await f.command("groupTabs", { windowId: 2, tabIds: [3, 4], name: "资料" }, "verify");
    assert.deepEqual(f.actions.map(a => a[0]), ["group", "name"]);
  }
});

test("permission loss during the membership check prevents naming", async t => {
  const f = fixture(t);
  const group = f.api.tabs.group;
  f.api.tabs.group = async options => {
    const id = await group(options);
    f.api.permissions.granted = false;
    return id;
  };
  await f.connect();
  f.send({ type: "command", kind: "groupTabs", windowId: 2, tabIds: [3, 4],
    name: "资料", request: 1, revision: f.profile().revision });
  await setImmediate();
  assert.equal((await f.status()).notice, "permission");
  assert.deepEqual(f.actions.map(a => a[0]), ["group"]);
  assert.equal(f.ports[0].closed, true);
});

test("all three rules preflight the whole selection before touching any page", async t => {
  const f = fixture(t);
  f.tabs[1].lastAccessed = 1;
  const protectedTabs = [
    { active: true }, { audible: true }, { pinned: true }, { discarded: true }, { groupId: 2 },
    { status: "loading" }, { pendingUrl: "https://next.example" }, { url: "chrome://settings" },
    { active: undefined }, { audible: null }, { pinned: 0 }, { discarded: undefined },
    { groupId: undefined }, { autoDiscardable: undefined }, { status: undefined },
  ];
  f.tabs.push(...protectedTabs.map((flags, i) => page(10 + i, { lastAccessed: 1, ...flags })));
  await f.connect();
  for (const tab of f.tabs.slice(2)) {
    const common = { windowId: 2, tabIds: [4, tab.id] };
    await f.command("classifyTabs", { ...common, name: "文档" }, "protected");
    await f.command("closeDuplicates", { ...common, keepTabId: 3 }, "protected");
    await f.command("discardIdle", { ...common, idleMinutes: 30 }, "protected");
  }
  assert.deepEqual(f.actions, []);
});

test("batch size, IDs, window, keeper and idle threshold are checked before execution", async t => {
  const f = fixture(t);
  f.tabs[1].lastAccessed = 1;
  f.tabs.push(page(6, { url: f.tabs[0].url + "different" }), page(7, { pendingUrl: f.tabs[0].url }));
  await f.connect();
  const common = { windowId: 2, tabIds: [4] };
  for (const tabIds of [[], [4, 4], ["4"], [-1], [4.1], [2 ** 31], Array.from({ length: 21 }, (_, i) => i)]) {
    await f.command("closeDuplicates", { ...common, tabIds, keepTabId: 3 }, "invalid");
    await f.command("discardIdle", { ...common, tabIds, idleMinutes: 30 }, "invalid");
  }
  for (const keepTabId of [undefined, "3", -1]) {
    await f.command("closeDuplicates", { ...common, keepTabId }, "invalid");
  }
  for (const idleMinutes of [undefined, "30", null, 0, -1, 30.5, 90, 10081]) {
    await f.command("discardIdle", { ...common, idleMinutes }, "invalid");
  }
  await f.command("closeDuplicates", { ...common, keepTabId: 3, idleMinutes: 30 }, "invalid");
  await f.command("discardIdle", { ...common, targetWindowId: 1, idleMinutes: 30 }, "invalid");
  await f.command("closeDuplicates", { ...common, keepTabId: 5 }, "stale");
  await f.command("closeDuplicates", { ...common, keepTabId: 4 }, "protected");
  await f.command("closeDuplicates", { ...common, keepTabId: 7 }, "protected");
  await f.command("closeDuplicates", { ...common, keepTabId: 3, tabIds: [4, 6] }, "protected");
  await f.command("discardIdle", { ...common, windowId: 1, idleMinutes: 30 }, "stale");
  assert.deepEqual(f.actions, []);
});

function simulateRemoval(f, after = () => {}) {
  f.api.tabs.remove = async id => {
    f.actions.push(["remove", id]);
    const index = f.tabs.findIndex(tab => tab.id === id);
    assert.notEqual(index, -1);
    f.tabs.splice(index, 1);
    f.api.tabs.onRemoved.fire(id, { windowId: 2, isWindowClosing: false });
    await after();
  };
}

test("classification allows fifty pages and both cleanup commands allow twenty", async t => {
  const f = fixture(t);
  const ids = Array.from({ length: 90 }, (_, i) => 10 + i);
  f.tabs.push(...ids.map(id => page(id, { lastAccessed: 1 })));
  simulateRemoval(f);
  await f.connect();
  await f.command("classifyTabs", { windowId: 2, tabIds: ids.slice(0, 50), name: "组".repeat(24) });
  await f.command("discardIdle", { windowId: 2, tabIds: ids.slice(50, 70), idleMinutes: 10080 });
  await f.command("closeDuplicates", { windowId: 2, tabIds: ids.slice(70), keepTabId: 3 });
  assert.deepEqual(f.actions[0][1].tabIds, ids.slice(0, 50));
  assert.deepEqual(f.actions.slice(2), ids.slice(50).map(id => [id < 80 ? "discard" : "remove", id]));
});

test("closing the lowest duplicate ID preserves the selected protected keeper and invalidates queued commands", async t => {
  const f = fixture(t);
  Object.assign(f.tabs[0], { pinned: true, groupId: 2, audible: true });
  f.tabs.unshift(page(0));
  simulateRemoval(f);
  await f.connect();
  const command = { type: "command", kind: "closeDuplicates", windowId: 2, tabIds: [0, 4],
    keepTabId: 3, revision: f.profile().revision };
  f.send({ ...command, request: 1 });
  f.send({ ...command, request: 2 });
  await setImmediate();
  assert.deepEqual(f.actions, [["remove", 0], ["remove", 4]]);
  assert.deepEqual(f.frames.filter(frame => frame.type === "result"), [
    { type: "result", request: 1, ok: true },
    { type: "result", request: 2, ok: false, error: "stale" },
  ]);
  assert.deepEqual(f.tabs.map(tab => tab.id), [3]);
  assert.equal(f.profile().windows[1].tabs[0].duplicateOf, null);
});

test("a vanished or changed keeper, changed target, reload or transient activation stops remaining closes", async t => {
  for (const change of [
    f => f.tabs.shift(), // The remaining target is now the final tab.
    f => f.windows[1].tabs.push({ ...f.tabs.shift(), windowId: 1 }),
    f => { f.tabs[0].pinned = true; },
    f => { f.tabs[1].active = true; },
    f => { f.tabs[1].pendingUrl = f.tabs[1].url; },
    f => { for (const tab of f.tabs) tab.url += "changed"; }, // Still duplicates, different private URL.
    f => f.api.tabs.onUpdated.fire(3, { status: "loading" }),
    f => f.api.tabs.onUpdated.fire(6, { url: f.tabs[1].url }),
    f => f.api.tabs.onActivated.fire({ tabId: 6, windowId: 2 }),
    f => f.api.tabs.onReplaced.fire(8, 3),
  ]) {
    const f = fixture(t);
    f.tabs.push(page(6));
    simulateRemoval(f, () => change(f));
    await f.connect();
    await f.command("closeDuplicates", { windowId: 2, tabIds: [4, 6], keepTabId: 3 }, "partial");
    assert.deepEqual(f.actions, [["remove", 4]]);
    await f.disconnect();
  }
});

test("a late page event during a batch read invalidates even an unchanged-looking result", async t => {
  const f = fixture(t);
  f.tabs.push(page(6));
  const getAll = f.api.windows.getAll;
  simulateRemoval(f, () => {
    f.api.windows.getAll = async options => {
      const result = await getAll(options);
      f.api.tabs.onUpdated.fire(6, { audible: true });
      f.api.windows.getAll = getAll;
      return result;
    };
  });
  await f.connect();
  await f.command("closeDuplicates", { windowId: 2, tabIds: [4, 6], keepTabId: 3 }, "partial");
  assert.deepEqual(f.actions, [["remove", 4]]);
});

test("Chrome rejecting a close stops the batch without retrying or relaying browser error details", async t => {
  const f = fixture(t);
  f.tabs.push(page(6), page(7));
  simulateRemoval(f, () => {
    f.api.tabs.remove = async id => {
      f.actions.push(["remove", id]);
      throw new Error("private browser failure");
    };
  });
  await f.connect();
  await f.command("closeDuplicates", { windowId: 2, tabIds: [4, 6, 7], keepTabId: 3 }, "partial");
  assert.deepEqual(f.actions, [["remove", 4], ["remove", 6]]);
  assert.deepEqual(f.tabs.map(tab => tab.id), [3, 6, 7]);
  assert.doesNotMatch(JSON.stringify(f.frames), /private/);
});

test("a disconnected or revoked batch cannot continue after reconnect, including queued requests", async t => {
  for (const reason of ["disconnect", "permission"]) {
    const f = fixture(t);
    f.tabs.push(page(6));
    const read = Promise.withResolvers();
    const getAll = f.api.windows.getAll;
    simulateRemoval(f, () => { f.api.windows.getAll = () => read.promise; });
    await f.connect();
    const command = { type: "command", kind: "closeDuplicates", windowId: 2, tabIds: [4, 6],
      keepTabId: 3, revision: f.profile().revision };
    f.send({ ...command, request: 1 });
    f.send({ ...command, request: 2, tabIds: [6] });
    await setImmediate();
    if (reason === "permission") f.api.permissions.onRemoved.fire({ permissions: ["tabGroups"] });
    else f.ports[0].onDisconnect.fire();
    assert.equal((await f.status()).state, "offline");
    f.api.windows.getAll = getAll;
    await f.connect();
    read.resolve(f.windows);
    await setImmediate();
    assert.deepEqual(f.actions, [["remove", 4]]);
    assert.deepEqual(f.frames.map(frame => frame.type), ["snapshot", "snapshot"]);
  }
});

test("idle discard checks the exact threshold, known activation time and Chrome discardability", async t => {
  const f = fixture(t);
  const now = 1_800_000_000_000;
  t.mock.method(Date, "now", () => now);
  const durations = [30, 60, 120, 360, 720, 1440, 4320, 10080];
  f.tabs.push(...durations.map((minutes, i) => page(10 + i, { lastAccessed: now - minutes * 60_000 })),
    page(20, { lastAccessed: now - 30 * 60_000 + 1 }), page(21, { lastAccessed: 1, autoDiscardable: false }));
  await f.connect();
  for (const id of [4, 20, 21]) {
    await f.command("discardIdle", { windowId: 2, tabIds: [10, id], idleMinutes: 30 }, "protected");
  }
  for (const [i, idleMinutes] of durations.entries()) {
    await f.command("discardIdle", { windowId: 2, tabIds: [10 + i], idleMinutes });
  }
  assert.deepEqual(f.actions, durations.map((_, i) => ["discard", 10 + i]));
});

test("idle discard stops at a reactivated or changed tab, Chrome rejection or failed verification", async t => {
  for (const cause of ["time", "discardability", "navigation", "failed", "verify"]) {
    const f = fixture(t);
    f.tabs[1].lastAccessed = 1;
    f.tabs.push(page(6, { lastAccessed: 1 }), page(7, { lastAccessed: 1 }));
    const discard = f.api.tabs.discard;
    f.api.tabs.discard = async id => {
      const result = await discard(id);
      if (id === 6 && cause === "failed") throw new Error("private failure");
      if (id === 6 && cause === "verify") return { id: 7, discarded: true };
      f.tabs.find(tab => tab.id === id).discarded = true;
      f.api.tabs.onUpdated.fire(id, { discarded: true });
      if (cause === "time") f.tabs[2].lastAccessed++;
      if (cause === "discardability") f.tabs[2].autoDiscardable = false;
      if (cause === "navigation") f.api.tabs.onUpdated.fire(6, { status: "loading" });
      return result;
    };
    await f.connect();
    await f.command("discardIdle", { windowId: 2, tabIds: [4, 6, 7], idleMinutes: 30 }, "partial");
    const attempted = ["failed", "verify"].includes(cause) ? [4, 6] : [4];
    assert.deepEqual(f.actions, attempted.map(id => ["discard", id]));
    assert.doesNotMatch(JSON.stringify(f.frames), /private/);
    await f.disconnect();
  }
});

test("explicit single-tab operations only target the confirmed tab and window", async t => {
  const f = fixture(t);
  f.tabs.push(page(6, { pinned: true }), page(7, { autoDiscardable: false }));
  await f.connect();
  const tab = { windowId: 2, tabIds: [4] };
  await f.command("activateTab", tab);
  await f.command("moveTab", { ...tab, targetWindowId: 7 }, "invalid");
  await f.command("moveTab", { ...tab, targetWindowId: 1 });
  await f.command("pinTab", tab);
  await f.command("unpinTab", { ...tab, tabIds: [6] });
  await f.command("discardTab", { ...tab, tabIds: [7] }, "protected");
  await f.command("discardTab", tab);
  assert.equal(f.tabs[1].discarded, true);
  f.tabs[1].discarded = false;
  await f.command("refresh");
  simulateRemoval(f);
  await f.command("closeTab", tab);
  assert.deepEqual(f.actions, [
    ["update", 4, { active: true }], ["focus", 2, { focused: true }],
    ["move", 4, { windowId: 1, index: -1 }], ["update", 4, { pinned: true }],
    ["update", 6, { pinned: false }], ["discard", 4], ["remove", 4],
  ]);
});

test("permission loss and disconnect cancel queued or in-flight work", async t => {
  const f = fixture(t);
  await f.connect();
  const message = { type: "command", kind: "closeTab", windowId: 2, tabIds: [4], revision: 1, request: 1 };
  f.send(message);
  f.api.permissions.onRemoved.fire({ permissions: ["tabs"] });
  await setImmediate();
  assert.equal((await f.status()).notice, "permission");
  await f.connect();
  const getAll = f.api.windows.getAll;
  f.api.windows.getAll = async options => {
    f.send({ ...message, kind: "disconnect" });
    return getAll(options);
  };
  f.send(message);
  await setImmediate();
  assert.equal((await f.status()).state, "offline");
  assert.deepEqual(f.actions, []);
});

test("an old window read cannot block offline release or commands after reconnect", async t => {
  const f = fixture(t);
  await f.connect();
  await f.command("setProxy", { mode: "direct" });
  const oldRead = Promise.withResolvers();
  const getAll = f.api.windows.getAll;
  f.api.windows.getAll = () => oldRead.promise;
  f.send({ type: "command", kind: "setProxy", mode: "local", port: 10808,
    revision: f.profile().revision, request: 20 });
  await setImmediate();
  await f.disconnect();
  f.api.windows.getAll = getAll;
  const release = f.popup({ action: "release" });
  await setImmediate();
  assert.deepEqual(f.actions.at(-1), ["clear", { scope: "regular_only" }]);
  assert.equal((await release).proxy.control, "available");
  await f.connect();
  await f.command("focusWindow", { windowId: 2 });
  const count = f.frames.length;
  oldRead.resolve(f.windows);
  await setImmediate();
  assert.equal(f.frames.length, count);
  assert.deepEqual(f.actions.map(([name]) => name), ["set", "clear", "focus"]);
});

test("offline release follows an actual proxy write and a disconnected waiter never writes", async t => {
  const f = fixture(t);
  await f.connect();
  const pending = Promise.withResolvers();
  const set = f.settings.set;
  f.settings.set = async options => {
    await pending.promise;
    return set(options);
  };
  f.send({ type: "command", kind: "setProxy", mode: "direct", revision: 1, request: 1 });
  await setImmediate();
  await f.disconnect();
  const release = f.popup({ action: "release" });
  await f.connect();
  f.send({ type: "command", kind: "setProxy", mode: "local", port: 10808, revision: 1, request: 2 });
  await setImmediate();
  await f.disconnect();
  assert.deepEqual(f.actions, []);
  pending.resolve();
  assert.equal((await release).proxy.control, "available");
  await setImmediate();
  assert.deepEqual(f.actions.map(([name]) => name), ["set", "clear"]);
});

test("popup release bounds both reads without clearing after timeout or replaying a clear", async t => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  for (const stalled of ["before", "after"]) {
    const f = fixture(t);
    f.settings.levelOfControl = "controlled_by_this_extension";
    await f.connect();
    const pending = Promise.withResolvers();
    const get = f.settings.get;
    const original = await get({ incognito: false });
    f.settings.get = options => stalled === "before" || f.actions.length ? pending.promise : get(options);
    const release = f.popup({ action: "release" });
    await setImmediate();
    t.mock.timers.tick(1000);
    f.settings.get = get;
    assert.deepEqual(await Promise.race([release, setImmediate("stalled")]), { error: "verify" });
    await f.command("refresh");
    await f.command("setProxy", { mode: "direct" });
    pending.resolve(original);
    await setImmediate();
    assert.deepEqual(f.actions.map(([name]) => name), stalled === "before" ? ["set"] : ["clear", "set"]);
    assert.equal((await f.status()).proxy.control, "ours");
  }
});

test("a poll with an old proxy reading cannot erase a later release confirmation", async t => {
  const f = fixture(t);
  f.settings.levelOfControl = "controlled_by_this_extension";
  const pending = Promise.withResolvers();
  const get = f.api.storage.local.get;
  f.api.storage.local.get = () => pending.promise;
  const poll = f.status();
  await setImmediate();
  f.api.storage.local.get = get;
  assert.equal((await f.popup({ action: "release" })).notice, "released");
  pending.resolve({});
  const old = await poll;
  assert.equal(old.proxy.control, "ours");
  assert.notEqual(old.notice, "released");
  assert.equal((await f.status()).notice, "released");
  f.settings.levelOfControl = "controlled_by_this_extension";
  assert.equal((await f.status()).notice, "");
});

test("an issued popup clear stays serialized while the user disconnects and reconnects", async t => {
  const f = fixture(t);
  t.mock.timers.enable({ apis: ["setTimeout"] });
  f.settings.levelOfControl = "controlled_by_this_extension";
  await f.connect();
  const pending = Promise.withResolvers();
  const clear = f.settings.clear;
  f.settings.clear = async options => {
    await pending.promise;
    await clear(options);
  };
  const release = f.popup({ action: "release" });
  await setImmediate();
  t.mock.timers.tick(2000);
  await f.disconnect();
  await f.connect();
  f.send({ type: "command", kind: "setProxy", mode: "direct", revision: 1, request: 1 });
  await setImmediate();
  assert.deepEqual(f.actions, []);
  pending.resolve();
  assert.notEqual((await release).notice, "released");
  await setImmediate();
  assert.deepEqual(f.actions.map(([name]) => name), ["clear"]);
  assert.equal(f.frames.at(-1).error, "stale");
});

test("a popup release while a proxy command reads windows invalidates that command", async t => {
  const f = fixture(t);
  await f.connect();
  await f.command("setProxy", { mode: "direct" });
  const read = Promise.withResolvers();
  const getAll = f.api.windows.getAll;
  f.api.windows.getAll = () => read.promise;
  f.send({ type: "command", kind: "setProxy", mode: "local", port: 10808,
    revision: f.profile().revision, request: 21 });
  await setImmediate();
  f.api.windows.getAll = getAll;
  const release = f.popup({ action: "release" });
  await setImmediate();
  assert.equal(f.actions.at(-1)[0], "clear");
  read.resolve(f.windows);
  await setImmediate();
  assert.equal((await release).proxy.control, "available");
  assert.deepEqual(f.frames.at(-1), { type: "result", request: 21, ok: false, error: "stale" });
  assert.deepEqual(f.actions.map(([name]) => name), ["set", "clear"]);
});

test("persistent exact and site rules are scoped, intersect and survive rebuilding the profile label", async t => {
  const f = fixture(t);
  f.tabs.push(page(6, { url: f.tabs[1].url + "changed" }),
    page(7, { url: "http://docs.example:8080/else" }), page(8, { url: "https://sub.docs.example/" }));
  await f.connect();
  const one = { windowId: 2, tabIds: [4] };
  await f.command("protectPage", one);
  const pageRule = f.profile().organizer.rules[0];
  await f.command("protectPage", one, "protected");
  await f.command("protectSite", one);
  const site = f.profile().organizer.rules[0];
  assert.deepEqual(f.profile().windows.flatMap(w => w.tabs.map(t => t.protection)),
    ["both", "both", "both", "site", "site", null]);
  assert.doesNotMatch(JSON.stringify(f.frames), /hash|salt|private|path|section/);
  assert.doesNotMatch(JSON.stringify(f.local), /https?:|private|path|section|文档/);
  await f.disconnect();
  delete f.local.profileId;
  await f.connect(false);
  assert.equal(f.profile().organizer, null);
  await f.command("clearHistory", {}, "blocked");
  await f.disconnect();
  f.api.permissions.granted = true;
  await f.connect();
  await f.command("removeRule", { entryId: site.id });
  assert.deepEqual(f.profile().windows.flatMap(w => w.tabs.map(t => t.pageRuleId)),
    [pageRule.id, pageRule.id, pageRule.id, null, null, null]);
  await f.command("removeRule", { entryId: site.id }, "stale");
  for (const [kind, args] of [["closeTab", one], ["discardTab", one],
    ["groupTabs", { ...one, tabIds: [4, 6], name: "QA" }], ["classifyTabs", { ...one, tabIds: [4, 6], name: "QA" }],
    ["discardIdle", { ...one, idleMinutes: 30 }], ["closeDuplicates", { ...one, keepTabId: 3 }]]) {
    await f.command(kind, args, "protected");
  }
  assert.deepEqual(f.actions, []);
  await f.command("removeRule", { entryId: pageRule.id });
  assert.equal(f.profile().organizer.rules.length, 0);
});

test("a malformed rules store fails closed, a failed rule write cannot remove existing protection", async t => {
  const f = fixture(t);
  f.local.organizationRules = { rules: [] };
  assert.equal((await f.popup({ action: "connect", alias: "QA", tabsEnabled: true })).notice, "storage");
  assert.equal(f.ports.length, 0);
  delete f.local.organizationRules;
  await f.connect();
  await f.command("protectSite", { windowId: 2, tabIds: [3] });
  const rule = f.profile().organizer.rules[0];
  f.api.storage.local.set = async () => { throw new Error("disk"); };
  await f.command("removeRule", { entryId: rule.id }, "storage");
  await f.command("closeTab", { windowId: 2, tabIds: [4] }, "protected");
  assert.deepEqual(f.actions, []);
});

test("history clear is atomic and cannot invalidate another connection or cross a reconnect", async t => {
  const f = fixture(t);
  simulateRemoval(f);
  await f.connect();
  await f.command("closeTab", { windowId: 2, tabIds: [4] });
  const row = f.profile().organizer.history[0];
  assert.ok(row.expiresAt > Date.now());
  const set = f.api.storage.local.set;
  f.api.storage.local.set = async () => { throw new Error("disk"); };
  await f.command("clearHistory", {}, "storage");
  assert.deepEqual(f.profile().organizer.history, [row]);
  f.api.storage.local.set = set;
  await f.disconnect();
  await f.connect();
  assert.deepEqual(f.profile().organizer.history, [{ ...row, expiresAt: null }]);
  await f.command("restore", { entryId: row.id }, "expired");
  await f.command("clearHistory");
  assert.deepEqual(f.local.organizationHistory, []);
  assert.deepEqual(f.actions, [["remove", 4]]);
});

test("disconnect releases organizer startup reads but waits for an issued history cleanup", async t => {
  for (const block of ["organizationRules", "organizationHistory", "cleanup"]) {
    const f = fixture(t);
    f.local.organizationHistory = [null];
    const pending = Promise.withResolvers();
    const { get, set } = f.api.storage.local;
    let waiting = false;
    f.api.storage.local.get = key => {
      if (String(key) !== block) return get(key);
      waiting = true;
      return pending.promise;
    };
    f.api.storage.local.set = async data => {
      if (block === "cleanup" && data.organizationHistory) {
        waiting = true;
        await pending.promise;
      }
      return set(data);
    };
    const old = f.popup({ action: "connect", alias: "QA", tabsEnabled: true });
    await setImmediate();
    assert.equal(waiting, true);
    await f.disconnect();
    Object.assign(f.api.storage.local, { get, set });
    const reconnect = f.connect();
    await setImmediate();
    assert.equal(f.ports.length, block === "cleanup" ? 0 : 1);
    if (block === "cleanup") pending.resolve();
    await reconnect;
    await f.command("discardTab", { windowId: 2, tabIds: [4] });
    if (block !== "cleanup") pending.resolve({ organizationHistory: [null] });
    await old;
    await setImmediate();
    assert.equal(f.local.organizationHistory.length, 1);
    assert.equal(f.ports.length, 1);
  }
});

test("a restore never reloads a pending internal navigation or a tab with uncertain activity", async t => {
  for (const change of [{ pendingUrl: "chrome://settings/" }, { active: undefined }, { status: "loading" }]) {
    const f = fixture(t);
    f.api.tabs.reload = async id => f.actions.push(["reload", id]);
    await f.connect();
    await f.command("discardTab", { windowId: 2, tabIds: [4] });
    const { id } = f.profile().organizer.history[0];
    Object.assign(f.tabs[1], change);
    await f.command("refresh");
    await f.command("restore", { entryId: id }, "stale");
    assert.equal(f.profile().organizer.history[0].expiresAt, null);
    assert.deepEqual(f.actions, [["discard", 4]]);
  }
});

test("disconnect releases a stalled restore preflight or verification without replay or late writes", async t => {
  for (const blockedRead of [2, 3]) {
    const f = fixture(t);
    f.api.tabs.reload = async id => {
      f.actions.push(["reload", id]);
      f.tabs[1].discarded = false;
    };
    await f.connect();
    await f.command("discardTab", { windowId: 2, tabIds: [4] });
    const { id } = f.profile().organizer.history[0];
    const getAll = f.api.windows.getAll;
    const pending = Promise.withResolvers();
    let reads = 0;
    f.api.windows.getAll = opts => ++reads === blockedRead ? pending.promise : getAll(opts);
    f.send({ type: "command", kind: "restore", entryId: id, revision: f.profile().revision, request: 20 });
    await setImmediate();
    assert.equal(reads, blockedRead);
    f.ports[0].onDisconnect.fire();
    f.api.windows.getAll = getAll;
    const reconnect = f.connect();
    await setImmediate();
    assert.equal(f.ports.length, 2);
    await reconnect;
    await f.command("clearHistory");
    const count = f.frames.length;
    pending.resolve(f.windows);
    await setImmediate();
    assert.equal(f.frames.length, count);
    assert.deepEqual(f.local.organizationHistory, []);
    assert.deepEqual(f.actions, blockedRead === 2 ? [["discard", 4]] : [["discard", 4], ["reload", 4]]);
  }
});

test("reconnect still waits for an issued restore mutation or history write", async t => {
  for (const block of ["reload", "save"]) {
    const f = fixture(t);
    await f.connect();
    await f.command("discardTab", { windowId: 2, tabIds: [4] });
    const { id } = f.profile().organizer.history[0];
    const pending = Promise.withResolvers();
    const set = f.api.storage.local.set;
    f.api.tabs.reload = async id => {
      f.actions.push(["reload", id]);
      if (block === "reload") await pending.promise;
      f.tabs[1].discarded = false;
    };
    f.api.storage.local.set = async data => {
      if (data.organizationHistory) await pending.promise;
      return set(data);
    };
    f.send({ type: "command", kind: "restore", entryId: id, revision: f.profile().revision, request: 20 });
    await setImmediate();
    assert.deepEqual(f.actions, [["discard", 4], ["reload", 4]]);
    await f.disconnect();
    const reconnect = f.connect();
    await setImmediate();
    assert.equal(f.ports.length, 1);
    pending.resolve();
    await reconnect;
    assert.equal(f.profile().windows[1].tabs[1].discarded, false);
    assert.equal(f.profile().organizer.history[0].status, block === "save" ? "restored" : "done");
    assert.equal(f.profile().organizer.history[0].expiresAt, null);
  }
});

test("a newly protected address prevents reopening without persisting the address", async t => {
  const f = fixture(t);
  simulateRemoval(f);
  await f.connect();
  await f.command("closeTab", { windowId: 2, tabIds: [4] });
  const { id } = f.profile().organizer.history[0];
  await f.command("protectPage", { windowId: 2, tabIds: [3] });
  await f.command("restore", { entryId: id }, "protected");
  assert.equal(f.profile().organizer.history[0].status, "restoreFailed");
  assert.doesNotMatch(JSON.stringify(f.local), /https?:|path|private|section|expiresAt|文档/);
});

test("recovery tolerates the first restored page finishing during the second preflight, without replay", async t => {
  const f = fixture(t);
  f.tabs.push(page(6));
  simulateRemoval(f);
  await f.connect();
  await f.command("closeDuplicates", { windowId: 2, tabIds: [4, 6], keepTabId: 3 });
  const { id } = f.profile().organizer.history[0];
  const get = f.api.windows.getAll;
  let reads = 0, next = 10;
  f.api.tabs.create = async ({ url, active, windowId }) => {
    const tab = page(next++, { url, active, windowId });
    f.tabs.push(tab);
    return tab;
  };
  f.api.windows.getAll = async opts => {
    if (next === 11 && ++reads === 2) f.api.tabs.onUpdated.fire(10, { status: "complete" });
    return get(opts);
  };
  await f.command("restore", { entryId: id });
  assert.ok(reads >= 3);
  assert.equal(f.profile().organizer.history[0].status, "restored");
  await f.command("restore", { entryId: id }, "expired");
  assert.deepEqual(f.tabs.map(t => t.id), [3, 10, 11]);
});

test("the 100-rule limit allows removal and re-adding without storing a full address", async t => {
  const f = fixture(t);
  const rules = Array.from({ length: 100 }, (_, i) => ({
    id: crypto.randomUUID(), at: Date.now(), scope: "site", host: "site" + i + ".example", hash: null,
  }));
  f.local.organizationRules = { salt: crypto.randomUUID(), rules };
  await f.connect();
  const args = { windowId: 2, tabIds: [4] };
  await f.command("protectPage", args, "full");
  await f.command("removeRule", { entryId: rules[4].id });
  await f.command("protectPage", args);
  assert.equal(f.profile().organizer.rules.length, 100);
  assert.equal(f.profile().windows[1].tabs[1].protection, "page");
  assert.doesNotMatch(JSON.stringify(f.local), /private|https?:/);
});

test("a successful close with failed history storage is not replayed and the live ticket remains visible", async t => {
  const f = fixture(t);
  simulateRemoval(f);
  await f.connect();
  f.api.storage.local.set = async () => { throw new Error("private"); };
  await f.command("closeTab", { windowId: 2, tabIds: [4] }, "storage");
  const entry = f.profile().organizer.history[0];
  assert.ok(entry.expiresAt > Date.now());
  assert.equal(entry.status, "done");
  assert.deepEqual(f.actions, [["remove", 4]]);
  assert.doesNotMatch(JSON.stringify(f.frames), /private/);
});

test("an unconfirmed browser mutation is reported as unknown with no recovery ticket", async t => {
  const f = fixture(t);
  await f.connect();
  await f.command("closeTab", { windowId: 2, tabIds: [4] }, "verify");
  const row = f.profile().organizer.history[0];
  assert.equal(row.status, "unknown");
  assert.equal(row.expiresAt, null);
});

test("a slow snapshot coalesces many throttle intervals into a single follow-up read", async t => {
  const f = fixture(t);
  await f.connect();
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const pending = Promise.withResolvers();
  const initial = structuredClone(f.windows);
  const getAll = f.api.windows.getAll;
  let reads = 0;
  f.api.windows.getAll = opts => ++reads === 1 ? pending.promise : getAll(opts);
  for (let i = 0; i < 50; i++) {
    f.tabs[1].title = "更新 " + i;
    f.api.tabs.onUpdated.fire(4, { title: f.tabs[1].title });
    t.mock.timers.tick(350);
    await setImmediate();
  }
  assert.equal(reads, 1);
  // An event in the next, incomplete interval is covered by the same follow-up.
  f.api.tabs.onUpdated.fire(4, {});
  pending.resolve(initial);
  await setImmediate();
  t.mock.timers.tick(350);
  await setImmediate();
  assert.equal(reads, 2);
  assert.equal(f.frames.length, 2);
  assert.equal(f.profile().windows[1].tabs[1].title, "更新 49");
});

test("a pending snapshot yields to commands before its follow-up and drops the follow-up on disconnect", async t => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  for (const disconnect of [false, true]) {
    const f = fixture(t);
    await f.connect();
    const pending = Promise.withResolvers();
    const getAll = f.api.windows.getAll;
    const reads = [];
    f.api.windows.getAll = opts => {
      reads.push(f.actions.length);
      return reads.length === 1 ? pending.promise : getAll(opts);
    };
    for (let i = 0; i < 3; i++) {
      f.api.tabs.onUpdated.fire(4, {});
      t.mock.timers.tick(350);
      await setImmediate();
    }
    f.send({ type: "command", kind: "focusWindow", windowId: 2, revision: f.profile().revision, request: 20 });
    if (disconnect) await f.disconnect();
    pending.resolve(f.windows);
    await setImmediate();
    // Only the command's preflight runs between the stalled read and the focus operation.
    assert.deepEqual(reads, disconnect ? [0] : [0, 0, 1, 1]);
    assert.equal(f.frames.length, disconnect ? 1 : 3);
    await f.disconnect();
  }
});

test("rapid changes coalesce and disconnected changes do not publish", async t => {
  const f = fixture(t);
  await f.connect();
  f.tabs[1].title = "新的标题";
  for (let i = 0; i < 20; i++) f.api.tabs.onUpdated.fire(4, { title: "新的标题" });
  assert.equal(f.frames.length, 1);
  await setTimeout(430);
  assert.equal(f.frames.length, 2);
  assert.equal(f.profile().windows[1].tabs[1].title, "新的标题");
  f.tabs[1].title = "断开";
  f.api.tabs.onUpdated.fire(4, {});
  await f.disconnect();
  await setTimeout(430);
  assert.equal(f.frames.length, 2);
});

test("window-only sessions revoke late tab grants and leave unrelated permissions alone", async t => {
  const f = fixture(t);
  const added = f.api.permissions.onAdded = event();
  const granted = new Set(["storage"]);
  f.api.permissions.contains = async ({ permissions }) => permissions.every(p => granted.has(p));
  f.api.permissions.remove = async ({ permissions }) => {
    f.actions.push(permissions);
    for (const name of permissions) granted.delete(name);
    return true;
  };
  await f.connect(false);
  granted.add("tabs").add("tabGroups");
  added.fire({ permissions: ["tabs", "tabGroups", "storage"] });
  await setImmediate();
  assert.deepEqual(f.actions, [["tabs", "tabGroups"]]);
  assert.deepEqual([...granted], ["storage"]);
  assert.equal((await f.status()).state, "connected");
  await f.disconnect();
  granted.add("tabs").add("tabGroups");
  added.fire({ permissions: ["tabs", "tabGroups"] });
  await f.connect();
  added.fire({ permissions: ["tabs", "tabGroups"] });
  await setImmediate();
  assert.equal(f.actions.length, 1);
  assert.equal((await f.status()).tabsEnabled, true);
});

test("a delayed permission check cannot revoke grants after reconnecting in tab mode", async t => {
  const f = fixture(t);
  const added = f.api.permissions.onAdded = event();
  await f.connect(false);
  const pending = Promise.withResolvers();
  const contains = f.api.permissions.contains;
  f.api.permissions.granted = true;
  f.api.permissions.contains = () => pending.promise;
  added.fire({ permissions: ["tabs"] });
  await setImmediate();
  f.api.permissions.contains = contains;
  await f.disconnect();
  await f.connect();
  pending.resolve(true);
  await setImmediate();
  assert.equal(f.api.permissions.granted, true);
  assert.equal((await f.status()).state, "connected");
});

test("window-only sessions close on unverified or stalled late permission removal", async t => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  for (const stalled of [false, true]) {
    const f = fixture(t);
    const added = f.api.permissions.onAdded = event();
    await f.connect(false);
    const contains = f.api.permissions.contains;
    const pending = Promise.withResolvers();
    f.api.permissions.granted = true;
    f.api.permissions.remove = async () => true;
    if (stalled) f.api.permissions.contains = () => pending.promise;
    added.fire({ permissions: ["tabs", "tabGroups"] });
    await setImmediate();
    if (stalled) t.mock.timers.tick(8000);
    assert.equal(f.ports[0].closed, true);
    f.api.permissions.contains = contains;
    pending.resolve(true);
    const status = await f.status();
    assert.equal(status.notice, "permission");
    assert.equal(status.tabsEnabled, true);
  }
});
