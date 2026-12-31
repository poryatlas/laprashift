import assert from "node:assert/strict";
import test from "node:test";
import { check } from "../chrome-extension/profile.mjs";
import { createRecovery } from "../chrome-extension/recovery.mjs";

const url = "https://example.test:8888/secret?code=value#draft";
const windowId = 301;
const key = "organizationHistory";
const age = 10 * 60_000;
const week = 7 * 24 * 60 * 60_000;
const allow = async () => false;
const guard = () => {};

function fixture(t) {
  const actions = [];
  const local = { profileId: "unrelated" };
  const state = {
    profile: {
      id: "profile-a", tabsEnabled: true,
      windows: [{ id: windowId, tabs: [] }, { id: 302, tabs: [] }],
    },
    privateState: new Map(),
  };
  const window = state.profile.windows[0];
  const tab = id => window.tabs.find(t => t.id === id);
  const info = id => state.privateState.get(id);
  function add(id, address = url) {
    window.tabs.push({
      id, active: false, discarded: false, pinned: false, audible: false, loading: false,
      protection: null, title: "sensitive title",
    });
    state.privateState.set(id, { url: address, pendingUrl: null, generation: 1, groupId: -1 });
  }
  function close(id) {
    window.tabs = window.tabs.filter(tab => tab.id !== id);
    state.privateState.delete(id);
  }
  [101, 102, 103].forEach(id => add(id));
  const api = {
    storage: { local: {
      get: async () => structuredClone(local),
      set: async data => Object.assign(local, structuredClone(data)),
    } },
    tabs: {
      async create(options) {
        actions.push(["create", options]);
        const id = 400 + actions.length;
        add(id, null);
        info(id).pendingUrl = options.url;
        return { id };
      },
      async ungroup(ids) {
        actions.push(["ungroup", ids]);
        for (const id of ids) info(id).groupId = -1;
      },
      async reload(id) {
        actions.push(["reload", id]);
        info(id).generation++;
        tab(id).discarded = false;
      },
    },
  };
  const history = createRecovery(api);
  t.after(history.dispose);
  const latest = () => history.list()[0];
  const read = async () => structuredClone(state);
  const restore = (id = latest().id, protectedUrl = allow) => history.restore(id, read, guard, protectedUrl);
  async function record(kind, tabIds = [101], completed = tabIds, error, changed = completed) {
    const before = await read();
    for (const id of changed) {
      if (kind.startsWith("close")) close(id);
      else if (kind.startsWith("discard")) tab(id).discarded = true;
      else info(id).groupId = 333;
    }
    await history.record(before, { kind, windowId, tabIds, name: "sensitive group" }, completed, await read(), error);
    return latest();
  }
  return { api, actions, history, local, state, window, tab, info, add, latest, record, restore, read };
}

test("history contains only the six summary fields and cannot resurrect tickets on reconnect", async t => {
  const f = fixture(t);
  const closed = await f.record("closeTab");
  const grouped = await f.record("classifyTabs", [102, 103]);
  assert.deepEqual(Object.keys(f.local).sort(), [key, "profileId"]);
  assert.deepEqual(f.local[key], [grouped, closed].map(({ expiresAt, ...row }) => {
    assert.equal(expiresAt, row.at + age);
    assert.match(row.id, /^[a-f0-9-]{36}$/);
    assert.equal(row.status, "done");
    assert.deepEqual(Object.keys(row).sort(), ["at", "completed", "id", "kind", "requested", "status"]);
    return row;
  }));
  assert.doesNotMatch(JSON.stringify([f.local, f.history.list()]), /sensitive|example|secret|draft|profile-a/);
  f.latest().kind = "bad";
  assert.equal(f.latest().kind, "classifyTabs");
  f.history.dispose();
  await assert.rejects(f.restore(closed.id), /expired/);
  const next = createRecovery(f.api);
  t.after(next.dispose);
  await next.load();
  assert.deepEqual(next.list(), f.local[key].map(row => ({ ...row, expiresAt: null })));
  await assert.rejects(next.restore(grouped.id, f.read, guard, allow), /expired/);
  assert.deepEqual(f.actions, []);
});

test("load purges old, duplicate, malformed and surplus records before exposing history", async t => {
  const f = fixture(t);
  const now = Date.now();
  t.mock.method(Date, "now", () => now);
  function row(overrides = {}) {
    return {
      id: crypto.randomUUID(), at: now, kind: "discardTab", requested: 1, completed: 1,
      status: "done", ...overrides,
    };
  }
  const good = Array.from({ length: 53 }, (_, i) => row({ at: now - i - 1 }));
  f.local[key] = [
    null, "private", {}, row({ id: "secret" }), row({ at: now + 1 }), row({ at: now - week }),
    row({ kind: "setProxy" }), row({ requested: 2 }), row({ completed: 2 }), row({ status: "secret" }),
    row({ completed: 0 }), row({ completed: 0, status: "restored" }), row({ status: "failed" }),
    row({ url }), row({ name: "private" }), row({ tabIds: [101] }), good[0], ...good.toReversed(),
  ];
  await f.history.load();
  assert.deepEqual(f.local[key], good.slice(0, 50));
  assert.equal(f.history.list().length, 50);
  f.local[key] = [row({ at: now - week }), row({ at: now - week + 1 })];
  await f.history.load();
  assert.equal(f.local[key].length, 1);
  assert.equal(f.latest().at, now - week + 1);
});

test("timers actively release tickets, with ten per connection and fifty rolling summaries", async t => {
  const f = fixture(t);
  const timers = new Set();
  t.mock.method(globalThis, "setTimeout", (fn, delay) => {
    assert.equal(delay, age);
    timers.add(fn);
    return fn;
  });
  t.mock.method(globalThis, "clearTimeout", fn => timers.delete(fn));
  for (let i = 0; i < 51; i++) {
    f.add(500 + i);
    await f.record("closeTab", [500 + i]);
  }
  assert.equal(f.local[key].length, 50);
  assert.equal(f.history.list().filter(r => r.expiresAt !== null).length, 10);
  assert.equal(timers.size, 10);
  const rows = f.history.list();
  await assert.rejects(f.restore(rows[10].id), /expired/);
  [...timers][0]();
  await assert.rejects(f.restore(rows[9].id), /expired/);
  await f.history.clear();
  assert.equal(timers.size, 0);
  assert.deepEqual(f.history.list(), []);
  assert.deepEqual(f.local, { profileId: "unrelated", [key]: [] });
  await assert.rejects(f.restore(rows[0].id), /expired/);
  await f.record("closeTab");
  f.history.dispose();
  assert.equal(timers.size, 0);
});

test("only acknowledged and verified changes qualify, including a failed batch's verified subset", async t => {
  const f = fixture(t);
  const failed = await f.record("closeTab", [101], [], "protected");
  assert.equal(failed.status, "failed");
  assert.equal(failed.expiresAt, null);
  const unknown = await f.record("closeTab", [101], [101], "verify", []);
  assert.equal(unknown.status, "unknown");
  assert.equal(unknown.completed, 0);
  assert.equal(unknown.expiresAt, null);
  const partial = await f.record("closeDuplicates", [101, 102], [101], "partial", [101, 102]);
  assert.equal(partial.status, "partial");
  assert.equal(partial.completed, 1);
  assert.equal(partial.requested, 2);
  await f.restore();
  assert.deepEqual(f.actions, [["create", { windowId, url, active: false }]]);
  assert.equal(f.latest().status, "restored");
  assert.equal(f.latest().expiresAt, null);
  await assert.rejects(f.restore(), /expired/);
});

test("unsafe addresses cannot be reopened or stored", async t => {
  const withUserInfo = new URL("https://example.test/");
  withUserInfo.username = "fixture";
  withUserInfo.password = "fixture";
  for (const address of [
    "chrome://settings", "file:///tmp/private", "javascript:void(0)", "data:text/plain,test",
    "https://user@example.test/", withUserInfo.href, "https://@example.test/",
    "https://example.test/\nsecret", "https://example.test\\other", "https:///example.test", "https://[",
  ]) {
    const f = fixture(t);
    f.info(101).url = address;
    const row = await f.record("closeTab");
    assert.equal(row.expiresAt, null, address);
    assert.ok(!JSON.stringify(f.local).includes(address));
    await assert.rejects(f.restore(), /expired/);
    assert.deepEqual(f.actions, []);
  }
});

test("a non-reopenable member cannot turn partial recovery into a success", async t => {
  const f = fixture(t);
  f.info(102).url = "https://user@example.test/";
  const row = await f.record("closeDuplicates", [101, 102]);
  assert.equal(row.completed, 2);
  await assert.rejects(f.restore(), /partial/);
  assert.deepEqual(f.actions, [["create", { windowId, url, active: false }]]);
  assert.equal(f.latest().status, "restorePartial");
});

test("closure recovery rejects changed scope, new protections and missing or reused identities", async t => {
  for (const change of [
    f => { f.state.profile.id = "profile-b"; },
    f => { f.state.profile.tabsEnabled = false; },
    f => { f.state.profile.windows.shift(); },
    f => f.add(101),
  ]) {
    const f = fixture(t);
    await f.record("closeTab");
    change(f);
    await assert.rejects(f.restore(), /stale/);
    await assert.rejects(f.restore(), /expired/);
    assert.equal(f.latest().status, "restoreFailed");
    assert.deepEqual(f.actions, []);
  }
  const f = fixture(t);
  const row = await f.record("closeTab");
  await assert.rejects(f.restore(row.id, async address => address === url), /protected/);
  assert.deepEqual(f.actions, []);
});

test("wake only the same still-discarded unprotected page, with a read after every reload", async t => {
  for (const change of [
    f => { f.tab(101).discarded = false; },
    f => { f.tab(101).active = true; },
    f => { f.tab(101).protection = "page"; },
    f => { f.info(101).generation++; },
    f => { f.info(101).url += "changed"; },
    f => { f.info(101).pendingUrl = url; },
    f => { f.info(101).groupId = 1000; },
    f => { f.state.profile.windows[1].tabs.push(f.window.tabs.shift()); },
  ]) {
    const f = fixture(t);
    await f.record("discardTab");
    change(f);
    await assert.rejects(f.restore(), /stale|protected/);
    assert.deepEqual(f.actions, []);
  }
  const f = fixture(t);
  await f.record("discardIdle", [101, 102]);
  await f.restore();
  assert.deepEqual(f.actions, [["reload", 101], ["reload", 102]]);
  assert.equal(f.latest().status, "restored");
  await f.record("discardTab");
  f.api.tabs.reload = async () => {};
  await assert.rejects(f.restore(), /verify/);
  assert.equal(f.latest().status, "restoreFailed");
});

test("group recovery requires exact original membership, page and group identity, and no protection", async t => {
  for (const change of [
    f => { f.info(103).groupId = 333; },
    f => { f.info(102).groupId = -1; },
    f => { f.info(101).groupId = f.info(102).groupId = 444; },
    f => { f.info(102).url += "changed"; },
    f => { f.info(101).generation++; },
    f => { f.tab(101).protection = "both"; },
  ]) {
    const f = fixture(t);
    await f.record("groupTabs", [101, 102]);
    change(f);
    await assert.rejects(f.restore(), /stale|protected/);
    assert.deepEqual(f.actions, []);
  }
  const f = fixture(t);
  await f.record("classifyTabs", [101, 102]);
  await f.restore();
  assert.deepEqual(f.actions, [["ungroup", [101, 102]]]);
  assert.equal(f.latest().status, "restored");
  await f.record("groupTabs", [101, 102]);
  f.api.tabs.ungroup = async () => { f.info(102).groupId = -1; };
  await assert.rejects(f.restore(), /partial/);
  assert.equal(f.local[key][0].status, "restorePartial");
});

test("each mutation is bracketed by a strict initial read and a verification read", async t => {
  const f = fixture(t);
  const { id } = await f.record("closeDuplicates", [101, 102]);
  const reads = [];
  await f.history.restore(id, verifying => {
    reads.push([verifying, f.actions.length]);
    return f.read();
  }, guard, allow);
  assert.deepEqual(reads, [[false, 0], [true, 1], [false, 1], [true, 2]]);
  assert.equal(f.latest().status, "restored");
});

test("a change during recovery stops the batch and the same ticket cannot be raced or retried", async t => {
  const f = fixture(t);
  await f.record("discardIdle", [101, 102]);
  const reload = f.api.tabs.reload;
  f.api.tabs.reload = async id => {
    await reload(id);
    f.tab(102).protection = "site";
  };
  await Promise.all([
    assert.rejects(f.restore(), /partial/),
    assert.rejects(f.restore(), /expired/),
  ]);
  assert.deepEqual(f.actions, [["reload", 101]]);
  assert.equal(f.latest().status, "restorePartial");
  await assert.rejects(f.restore(), /expired/);
});

test("expiry, disposal and the connection guard are checked again after asynchronous lookups", async t => {
  let now = Date.now();
  t.mock.method(Date, "now", () => now);
  for (const change of ["expiry", "dispose", "disconnect"]) {
    const f = fixture(t);
    const { id } = await f.record("closeTab");
    let connected = true;
    const read = async () => {
      if (change === "expiry") now += age;
      if (change === "dispose") f.history.dispose();
      if (change === "disconnect") connected = false;
      return f.read();
    };
    await assert.rejects(f.history.restore(id, read, () => check(connected, "stale"), allow), /expired|stale/);
    assert.deepEqual(f.actions, []);
  }
});

test("unverified creation and failed storage writes never replay the mutation", async t => {
  const f = fixture(t);
  await f.record("closeTab");
  const create = f.api.tabs.create;
  f.api.tabs.create = async () => ({ id: 102 });
  await assert.rejects(f.restore(), /verify/);
  assert.equal(f.latest().status, "restoreFailed");
  f.api.tabs.create = create;
  f.api.storage.local.set = async () => { throw new Error("storage internals"); };
  await assert.rejects(f.record("closeTab", [102]), /^Error: storage$/);
  await assert.rejects(f.restore(), /^Error: storage$/);
  assert.equal(f.latest().status, "restored");
  await assert.rejects(f.restore(), /expired/);
  assert.deepEqual(f.actions, [["create", { windowId, url, active: false }]]);
});
