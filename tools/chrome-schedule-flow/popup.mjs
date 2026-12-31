// Test script loaded only in the isolated copy of the packaged popup page.
import { base, local } from "./settings.mjs";

const byId = id => document.getElementById(id);
const offline = () => byId("status").dataset.state === "offline" && !byId("connect").disabled;
const localMode = () => byId("mode").textContent === "127.0.0.1:" + local && !byId("release").disabled;
const signal = async name => (await (await fetch(base + "signals")).json()).includes(name);
const report = { ok: false, mode: "popup" };
function check(ok, message) {
  if (!ok) throw Error(message);
}
async function until(test, label) {
  for (let i = 0; i < 125; i++) {
    if (await test()) return;
    await new Promise(resolve => setTimeout(resolve, 80));
  }
  throw Error("Timeout awaiting " + label);
}

let stage = "popup startup";
async function exercise() {
  const { prior } = await chrome.storage.session.get("prior");
  if (prior !== undefined) await chrome.tabs.remove(prior);
  await until(offline, "initial status");
  check(byId("access").dataset.state === "none" && !byId("tabs").checked, "unexpected permissions");
  const alias = byId("alias");
  if (prior === undefined) {
    check(byId("release").disabled, "unexpected initial proxy");
    stage = "connection";
    alias.value = "Reconnect QA";
    alias.dispatchEvent(new Event("input"));
    byId("connect").click();
    await until(() => signal("first"), "first handshake");
    await until(() => offline() && localMode(), "offline proxy readback");
    stage = "popup reload";
    const tab = await chrome.tabs.getCurrent();
    await chrome.storage.session.set({ prior: tab.id });
    await chrome.tabs.create({
      windowId: tab.windowId, active: true, url: chrome.runtime.getURL("popup.html"),
    });
    return;
  }
  stage = "reconnect";
  check(alias.value === "Reconnect QA" && localMode(), "lost alias or proxy on reopen");
  byId("connect").click();
  await until(() => signal("second"), "second handshake");
  await until(() => byId("status").dataset.state === "connected", "connected status");
  check(alias.disabled && byId("tabs").disabled && localMode(), "connected controls");
  stage = "proxy";
  const response = await fetch("http://route.invalid" + new URL(base).pathname + "check",
    { cache: "no-store", credentials: "omit", redirect: "error" });
  check(response.ok && await response.text() === "local", "proxy route");
  stage = "release";
  byId("connect").click();
  await until(() => offline() && localMode(), "manual disconnect");
  byId("release").click();
  await until(() => byId("notice").hasAttribute("data-success"), "offline release");
  check(offline() && byId("release").disabled && byId("access").dataset.state === "none" &&
    byId("mode").textContent !== "127.0.0.1:" + local, "stale popup state");
  report.ok = true;
}

try {
  await exercise();
} catch {
  report.failure = stage;
}
if (report.ok || report.failure) {
  const current = await chrome.windows.getCurrent();
  await fetch(base + "report", { method: "POST", body: JSON.stringify(report) });
  await chrome.windows.remove(current.id);
}
