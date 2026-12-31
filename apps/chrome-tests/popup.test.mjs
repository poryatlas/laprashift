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

test("popup asks for optional access only on submit, respects denial and releases offline", async t => {
  const html = await readFile(new URL("../chrome-extension/popup.html", import.meta.url), "utf8");
  const nodes = Object.fromEntries([...html.matchAll(/id="([^"]+)"/g)].map(m => [m[1], element()]));
  const form = element();
  const calls = [];
  const data = {
    alias: "", tabsEnabled: false, state: "offline",
    proxy: { mode: "local", port: 10808, control: "ours" },
  };
  let poll;
  let granted = false;
  t.mock.method(globalThis, "setInterval", fn => { poll = fn; });
  globalThis.document = {
    getElementById: id => nodes[id],
    querySelector: selector => selector === "form" ? form : null,
  };
  globalThis.chrome = {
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
  await import("../chrome-extension/popup.js");
  await setImmediate();
  assert.deepEqual(calls, [{ action: "status" }]);
  assert.equal(nodes.status.textContent, "未连接");
  assert.equal(nodes.mode.textContent, "127.0.0.1:10808");
  assert.equal(nodes.release.disabled, false);
  nodes.release.dispatch("click");
  await setImmediate();
  assert.equal(nodes.release.disabled, true);
  assert.equal(nodes.status.textContent, "未连接");
  nodes.alias.value = "长".repeat(25);
  nodes.alias.dispatch("input");
  assert.notEqual(nodes.alias.validationMessage, "");
  nodes.alias.value = " 工作 ";
  nodes.alias.dispatch("input");
  assert.equal(nodes.alias.validationMessage, "");
  nodes.tabs.checked = true;
  form.dispatch("submit");
  await setImmediate();
  assert.deepEqual(calls.slice(-2), [{ permissions: ["tabs", "tabGroups"] }, { action: "status" }]);
  assert.match(nodes.notice.textContent, /权限/);
  granted = true;
  form.dispatch("submit");
  await setImmediate();
  assert.deepEqual(calls.at(-1), { action: "connect", alias: "工作", tabsEnabled: true });
  assert.equal(nodes.status.textContent, "正在连接");
  assert.equal(nodes.alias.disabled, true);
  data.state = "connected";
  await poll();
  assert.equal(nodes.status.textContent, "已连接");
  form.dispatch("submit");
  await setImmediate();
  assert.deepEqual(calls.at(-1), { action: "disconnect" });
  assert.equal(nodes.alias.disabled, false);
  nodes.tabs.checked = false;
  form.dispatch("submit");
  await setImmediate();
  assert.deepEqual(calls.slice(-2), [
    { action: "disconnect" }, { action: "connect", alias: "工作", tabsEnabled: false },
  ]);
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
