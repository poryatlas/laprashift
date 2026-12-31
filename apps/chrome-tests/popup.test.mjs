import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { setImmediate } from "node:timers/promises";

function element() {
  const handlers = new Map();
  return {
    dataset: {}, value: "",
    toggleAttribute() {},
    removeAttribute() {},
    setCustomValidity(message) { this.validationMessage = message; },
    addEventListener(name, handler) { handlers.set(name, handler); },
    dispatch(name) { handlers.get(name)({ preventDefault() {} }); },
  };
}

async function fixture(t, initial = {}, session = {}) {
  const html = await readFile(new URL("../chrome-extension/popup.html", import.meta.url), "utf8");
  const nodes = Object.fromEntries([...html.matchAll(/id="([^"]+)"/g)].map(m => [m[1], element()]));
  const form = element();
  const calls = [];
  const data = {
    alias: "", tabsEnabled: false, state: "offline",
    proxy: { mode: "local", port: 10808, control: "ours" },
    ...initial,
  };
  let poll;
  let granted = false;
  t.mock.method(globalThis, "setInterval", fn => { poll = fn; });
  globalThis.document = {
    getElementById: id => nodes[id],
    querySelector: selector => selector === "form" ? form : null,
  };
  globalThis.chrome = {
    storage: { session: {
      async get(key) { return { [key]: await session[key] }; },
      async set(values) { Object.assign(session, values); },
      async remove(key) { delete session[key]; },
    } },
    permissions: {
      request: async options => {
        calls.push(options);
        return granted;
      },
    },
    runtime: {
      sendMessage: async message => {
        calls.push(message);
        if (message.action === "release") data.proxy = { mode: "system", port: null, control: "available" };
        if (message.action === "connect") Object.assign(data, message, { state: "connecting" });
        if (message.action === "disconnect") data.state = "offline";
        return data;
      },
    },
  };
  t.after(() => {
    delete globalThis.document;
    delete globalThis.chrome;
  });
  await import("../chrome-extension/popup.js?" + encodeURIComponent(t.name));
  await setImmediate();
  return { nodes, form, data, calls, poll, grant: () => { granted = true; } };
}

test("offline metadata recovers after a timeout without overwriting edits to either field", async t => {
  const { nodes, data, poll } = await fixture(t, { alias: null, tabsEnabled: null });
  Object.assign(data, { alias: "工作", tabsEnabled: true });
  await poll();
  assert.equal(nodes.alias.value, "工作");
  assert.equal(nodes.tabs.checked, true);
  Object.assign(data, { alias: null, tabsEnabled: null });
  await poll();
  assert.equal(nodes.alias.value, "工作");
  assert.equal(nodes.tabs.checked, true);
  nodes.alias.value = "个人";
  nodes.alias.dispatch("input");
  Object.assign(data, { alias: "工作", tabsEnabled: false });
  await poll();
  assert.equal(nodes.alias.value, "个人");
  assert.equal(nodes.tabs.checked, false);
  nodes.tabs.checked = true;
  nodes.tabs.dispatch("change");
  await poll();
  assert.equal(nodes.tabs.checked, true);
});

test("popup asks for optional access only on submit, respects denial and releases offline", async t => {
  const { nodes, form, data, calls, poll, grant } = await fixture(t);
  assert.deepEqual(calls, [{ action: "status" }]);
  assert.equal(nodes.status.textContent, "未连接");
  assert.equal(nodes.mode.textContent, "127.0.0.1:10808");
  assert.equal(nodes.release.disabled, false);
  nodes.release.dispatch("click");
  await setImmediate();
  assert.equal(nodes.release.disabled, true);
  assert.equal(nodes.status.textContent, "未连接");
  data.proxy = { mode: "direct", port: null, control: "other" };
  await poll();
  assert.equal(nodes.release.disabled, false);
  assert.match(nodes.release.textContent, /清除/);
  assert.match(nodes.hint.textContent, /LapraShift/);
  data.proxy.control = "policy";
  await poll();
  assert.equal(nodes.release.disabled, true);
  nodes.alias.value = "长".repeat(25);
  nodes.alias.dispatch("input");
  assert.notEqual(nodes.alias.validationMessage, "");
  nodes.alias.value = " 工作 ";
  nodes.alias.dispatch("input");
  assert.equal(nodes.alias.validationMessage, "");
  nodes.tabs.checked = true;
  nodes.tabs.dispatch("change");
  form.dispatch("submit");
  await setImmediate();
  assert.deepEqual(calls.slice(-2), [{ permissions: ["tabs", "tabGroups"] }, { action: "status" }]);
  assert.match(nodes.notice.textContent, /权限/);
  grant();
  form.dispatch("submit");
  await setImmediate();
  assert.deepEqual(calls.at(-1), { action: "connect", alias: "工作", tabsEnabled: true });
  assert.equal(nodes.status.textContent, "正在连接");
  assert.equal(nodes.alias.disabled, true);
  assert.equal(nodes.tabs.disabled, true);
  data.state = "connected";
  await poll();
  assert.equal(nodes.status.textContent, "已连接");
  assert.equal(nodes.tabs.disabled, true);
  form.dispatch("submit");
  await setImmediate();
  assert.deepEqual(calls.at(-1), { action: "disconnect" });
  assert.equal(nodes.alias.disabled, false);
  assert.equal(nodes.tabs.disabled, false);
  nodes.tabs.checked = false;
  form.dispatch("submit");
  await setImmediate();
  assert.deepEqual(calls.slice(-2), [
    { action: "disconnect" }, { action: "connect", alias: "工作", tabsEnabled: false },
  ]);
});

test("popup can cancel a pending permission or connection, ignoring old responses after retry", async t => {
  const { nodes, form, calls } = await fixture(t);
  const permission = Promise.withResolvers();
  chrome.permissions.request = () => permission.promise;
  nodes.alias.value = "QA";
  nodes.tabs.checked = true;
  form.dispatch("submit");
  assert.equal(nodes.connect.disabled, false);
  assert.equal(nodes.connect.textContent, "取消连接");
  form.dispatch("submit");
  await setImmediate();
  assert.equal(nodes.status.textContent, "未连接");
  const connecting = Promise.withResolvers();
  const send = chrome.runtime.sendMessage;
  chrome.runtime.sendMessage = message => message.action === "connect" ? connecting.promise : send(message);
  nodes.tabs.checked = false;
  form.dispatch("submit");
  await setImmediate();
  assert.equal(nodes.connect.disabled, false);
  assert.equal(nodes.connect.textContent, "取消连接");
  form.dispatch("submit");
  await setImmediate();
  chrome.runtime.sendMessage = send;
  nodes.alias.value = "New";
  form.dispatch("submit");
  await setImmediate();
  assert.equal(nodes.status.textContent, "正在连接");
  permission.resolve(true);
  connecting.reject(new Error("expired"));
  await setImmediate();
  assert.equal(nodes.alias.value, "New");
  assert.equal(nodes.notice.textContent, "");
  assert.equal(calls.filter(m => m.action === "connect").length, 1);
});

test("an edited checkbox cannot hide failed revocation, partial grants or unreadable access", async t => {
  const { nodes, form, data, poll } = await fixture(t, { alias: "QA", tabsEnabled: true, tabAccess: "granted" });
  assert.equal(nodes.access.textContent, "已授权");
  nodes.tabs.checked = false;
  nodes.tabs.dispatch("change");
  chrome.runtime.sendMessage = async () => ({ ...data, notice: "permission" });
  form.dispatch("submit");
  await setImmediate();
  assert.equal(nodes.tabs.checked, false);
  assert.equal(nodes.access.textContent, "已授权");
  assert.match(nodes.notice.textContent, /仍有权限/);
  for (const [tabAccess, label] of [["partial", "部分授权"], ["unknown", "未能核实"], ["none", "未授权"]]) {
    data.tabAccess = tabAccess;
    await poll();
    assert.equal(nodes.access.textContent, label);
    assert.equal(nodes.tabs.checked, false);
  }
  chrome.runtime.sendMessage = async () => { throw new Error("private"); };
  await poll();
  assert.equal(nodes.access.textContent, "未能核实");
});

test("denial keeps the retry choice separate from the actual grant", async t => {
  const { nodes, form, calls, poll, data } = await fixture(t, { alias: "QA", tabAccess: "none" });
  nodes.tabs.checked = true;
  nodes.tabs.dispatch("change");
  form.dispatch("submit");
  await setImmediate();
  await poll();
  assert.equal(nodes.tabs.checked, true);
  assert.equal(nodes.access.textContent, "未授权");
  assert.ok(!calls.some(m => m.action === "connect"));
  Object.assign(data, { state: "connected", tabsEnabled: true, tabAccess: "granted" });
  await poll();
  assert.equal(nodes.notice.textContent, "");
});

test("a different saved alias supersedes a restored draft but not a manual edit", async t => {
  const { nodes, data, poll } = await fixture(t, { alias: "Old", tabAccess: "none" },
    { permissionDraft: { alias: "QA", previous: "Old", time: Date.now() } });
  assert.equal(nodes.alias.value, "QA");
  data.alias = "New";
  await poll();
  assert.equal(nodes.alias.value, "New");
  nodes.alias.value = "Edited";
  nodes.alias.dispatch("input");
  data.alias = "Another";
  await poll();
  assert.equal(nodes.alias.value, "Edited");
});

test("a delayed session read restores the draft before the next poll", async t => {
  const pending = Promise.withResolvers();
  const { nodes } = await fixture(t, { alias: "Old", tabAccess: "unknown", tabsEnabled: null },
    { permissionDraft: pending.promise });
  assert.match(nodes.next.textContent, /撤销/);
  pending.resolve({ alias: "QA", previous: "Old", time: Date.now() });
  await setImmediate();
  assert.equal(nodes.alias.value, "QA");
});

test("an active session with partial grants never suggests clicking a nonexistent connect button", async t => {
  const { nodes } = await fixture(t, { state: "connected", tabAccess: "partial", notice: "permission" });
  assert.match(nodes.notice.textContent, /断开/);
  assert.doesNotMatch(nodes.notice.textContent, /点击连接/);
  assert.equal(nodes.next.textContent, "");
});

test("permission draft is written before a popup can close, with no wait before the user gesture", async t => {
  const session = {};
  const { nodes, form } = await fixture(t, { tabAccess: "none" }, session);
  nodes.alias.value = "QA";
  nodes.alias.dispatch("input");
  nodes.tabs.checked = true;
  nodes.tabs.dispatch("change");
  assert.match(nodes.next.textContent, /重新打开/);
  const pending = Promise.withResolvers();
  let asked = false;
  chrome.permissions.request = () => { asked = true; return pending.promise; };
  form.dispatch("submit");
  assert.equal(asked, true);
  assert.equal(session.permissionDraft.alias, "QA");
  assert.equal(session.permissionDraft.previous, "");
  form.dispatch("submit");
  await setImmediate();
  assert.equal(session.permissionDraft, undefined);
  pending.resolve(true);
  await setImmediate();
  assert.equal(nodes.status.textContent, "未连接");
});

for (const granted of [true, false]) {
  test("reopening after " + (granted ? "approval" : "denial") + " restores only the alias, never a connection or a grant", async t => {
    const session = { permissionDraft: { alias: "QA", previous: "", time: Date.now() } };
    const { nodes, calls, poll } = await fixture(t, {
      tabAccess: granted ? "granted" : "none", tabsEnabled: granted,
    }, session);
    await poll();
    assert.equal(nodes.alias.value, "QA");
    assert.equal(nodes.tabs.checked, granted);
    assert.match(nodes.next.textContent, granted ? /确认别名/ : /未授权/);
    assert.ok(calls.every(m => m.action === "status"));
    nodes.alias.value = "New";
    nodes.alias.dispatch("input");
    await poll();
    assert.equal(nodes.alias.value, "New");
  });
}

for (const [reason, draft] of [
  ["outdated", { previous: "Old" }],
  ["expired", { time: 1 }],
  ["invalid", { alias: "\n" }],
]) {
  test(reason + " drafts cannot overwrite a saved alias", async t => {
    const session = { permissionDraft: { alias: "QA", previous: "Current", time: Date.now(), ...draft } };
    const { nodes, poll } = await fixture(t, { alias: "Current" }, session);
    await poll();
    assert.equal(nodes.alias.value, "Current");
  });
}

test("a rejected permission request keeps the denial prompt across polls without connecting", async t => {
  const { nodes, form, calls, poll } = await fixture(t, { alias: "QA", tabsEnabled: true });
  chrome.permissions.request = async () => { throw new Error("private"); };
  form.dispatch("submit");
  await setImmediate();
  const prompt = nodes.notice.textContent;
  assert.match(prompt, /重新授权/);
  assert.equal(nodes.status.textContent, "未连接");
  await poll();
  assert.equal(nodes.notice.textContent, prompt);
  assert.ok(calls.every(m => m.action === "status"));
});

test("cancelling a permission prompt cannot disconnect a different popup's connection", async t => {
  const { nodes, form, calls, data, poll } = await fixture(t, { alias: "QA", tabsEnabled: true });
  const pending = Promise.withResolvers();
  chrome.permissions.request = () => pending.promise;
  form.dispatch("submit");
  Object.assign(data, { alias: "New", state: "connected" });
  form.dispatch("submit");
  await setImmediate();
  assert.deepEqual(calls.at(-1), { action: "status" });
  assert.equal(nodes.status.textContent, "已连接");
  pending.reject(new Error("expired"));
  await setImmediate();
  await poll();
  assert.equal(nodes.alias.value, "New");
  assert.equal(nodes.notice.textContent, "");
  assert.ok(calls.every(m => m.action === "status"));
});

test("a pending release leaves polling and connection controls usable without repeating the write", async t => {
  const { nodes, form, calls, data, poll } = await fixture(t, { alias: "QA", state: "connected" });
  const pending = Promise.withResolvers();
  const send = chrome.runtime.sendMessage;
  chrome.runtime.sendMessage = message => {
    if (message.action !== "release") return send(message);
    calls.push(message);
    return pending.promise;
  };
  nodes.release.dispatch("click");
  assert.equal(nodes.connect.disabled, false);
  await poll();
  assert.equal(calls.at(-1).action, "status");
  assert.equal(nodes.release.disabled, true);
  form.dispatch("submit");
  await setImmediate();
  assert.equal(nodes.status.textContent, "未连接");
  assert.equal(nodes.release.disabled, true);
  form.dispatch("submit");
  await setImmediate();
  assert.equal(nodes.status.textContent, "正在连接");
  pending.resolve({ ...data, state: "offline", notice: "released" });
  await setImmediate();
  assert.equal(nodes.status.textContent, "正在连接");
  assert.equal(nodes.notice.textContent, "");
  assert.equal(calls.filter(m => m.action === "release").length, 1);
});

test("repeated status errors keep working controls and a missing proxy never hides disconnect", async t => {
  const { nodes, form, data, poll } = await fixture(t);
  const send = chrome.runtime.sendMessage;
  chrome.runtime.sendMessage = async () => ({ error: "failed" });
  nodes.release.dispatch("click");
  await setImmediate();
  assert.equal(nodes.status.textContent, "未连接");
  assert.equal(nodes.connect.disabled, false);
  assert.equal(nodes.release.disabled, false);
  assert.match(nodes.notice.textContent, /失败/);
  chrome.runtime.sendMessage = send;
  data.proxy = null;
  data.state = "connected";
  await poll();
  assert.equal(nodes.status.textContent, "已连接");
  assert.equal(nodes.connect.textContent, "断开连接");
  assert.equal(nodes.release.disabled, true);
  assert.match(nodes.mode.textContent, /无法/);
  form.dispatch("submit");
  await setImmediate();
  assert.equal(nodes.status.textContent, "未连接");
});

test("service worker accepts popup requests only from its own extension popup", async t => {
  let listener;
  globalThis.chrome = {
    runtime: {
      id: "test",
      getURL: path => "chrome-extension://test/" + path,
      onMessage: { addListener: handle => { listener = handle; } },
    },
  };
  t.after(() => { delete globalThis.chrome; });
  await import("../chrome-extension/background.js");
  const url = chrome.runtime.getURL("popup.html");
  const denied = () => assert.fail("untrusted sender received a response");
  assert.equal(listener({ action: "connect" }, { id: "other", url }, denied), undefined);
  assert.equal(listener({ action: "connect" }, { id: "test", url: "https://example.org/" }, denied), undefined);
  const result = await new Promise(resolve => listener({ action: "unsupported" }, { id: "test", url }, resolve));
  assert.deepEqual(result, { error: "invalid" });
});
