export const tabPermissions = { permissions: ["tabs", "tabGroups"] };
const maxWindows = 32;
const maxTabs = 500;
const idleThresholds = [30, 60, 120, 360, 720, 1440, 4320, 10080];
const scope = "regular_only";

class Rejected extends Error {}

export function check(condition, reason = "invalid") {
  if (!condition) throw new Rejected(reason);
}

export function errorCode(error) {
  return error instanceof Rejected ? error.message : "failed";
}

export function validName(value) {
  return typeof value === "string" && value.trim() !== "" &&
    [...value.trim()].length <= 24 && !/[\p{Cc}\p{Bidi_Control}]/u.test(value);
}

export function validSequence(value) {
  return Number.isInteger(value) && value > 0 && value <= 0xffffffff;
}

function validId(value) {
  return Number.isInteger(value) && value >= 0 && value <= 0x7fffffff;
}

function validPort(value) {
  return Number.isInteger(value) && value >= 1 && value <= 65535;
}

function describeProxy({ levelOfControl, value }) {
  const control = {
    controllable_by_this_extension: "available",
    controlled_by_this_extension: "ours",
    controlled_by_other_extensions: "other",
    not_controllable: "policy",
  }[levelOfControl] ?? "policy";
  const server = value.rules?.singleProxy;
  if (value.mode === "fixed_servers" && server?.host === "127.0.0.1" &&
      (server.scheme ?? "http") === "http" && validPort(server.port) &&
      !value.rules.bypassList?.length) {
    return { mode: "local", port: server.port, control };
  }
  const mode = ["direct", "system"].includes(value.mode) ? value.mode : "external";
  return { mode, port: null, control };
}

export async function readProxy(api) {
  return describeProxy(await api.proxy.settings.get({ incognito: false }));
}

// The public "external" mode hides information such as PAC URLs. Compare the
// actual settings locally, after the slower window and rule reads have finished.
export async function recheckProxy(api, { profile, proxyValue }) {
  const setting = await api.proxy.settings.get({ incognito: false });
  const { control } = describeProxy(setting);
  check(["available", "ours"].includes(control), "blocked");
  check(control === profile.proxy.control && JSON.stringify(setting.value) === JSON.stringify(proxyValue), "stale");
}

// Another extension can mask our saved value. Clearing regular_only removes
// just our layer, even while that other extension is in control.
export async function releaseProxy(api, current, readBack = () => readProxy(api)) {
  if (current.control === "available") return;
  check(["ours", "other"].includes(current.control), "blocked");
  await api.proxy.settings.clear({ scope });
  const after = await readBack().catch(() => null);
  check(after && after.control !== "ours", "verify");
}

async function changeProxy(api, snapshot, mode, port) {
  const current = snapshot.profile.proxy;
  check(["local", "direct", "release"].includes(mode));
  check(mode === "local" ? validPort(port) : port == null);
  check(["available", "ours"].includes(current.control), "blocked");
  if (mode === "release") return releaseProxy(api, current);
  const value = mode === "local" ? {
    mode: "fixed_servers",
    rules: { singleProxy: { scheme: "http", host: "127.0.0.1", port } },
  } : { mode: "direct" };
  await api.proxy.settings.set({ value, scope });
  const after = await readProxy(api).catch(() => null);
  // A higher-priority extension can mask our write before readback. The
  // serialized writer still owns our extension's layer. Restore only its
  // previous value, never copy a value from a different controller.
  if (after?.control === "other") {
    if (current.control === "ours") {
      await api.proxy.settings.set({ value: snapshot.proxyValue, scope });
    } else {
      await releaseProxy(api, after);
    }
    check(false, "verify");
  }
  check(after?.control === "ours" && after.mode === mode && after.port === (port ?? null), "verify");
}

function webHost(address) {
  if (typeof address !== "string" || !/^https?:\/\//i.test(address)) return "";
  try {
    const { protocol, hostname } = new URL(address);
    if (["http:", "https:"].includes(protocol) && /^[a-z0-9.:\[\]_-]{1,253}$/i.test(hostname)) {
      return hostname;
    }
  } catch { /* No committed URL. */ }
  return "";
}

function safeTitle(title, host) {
  if (!host) return "内部或非网页标签";
  // Chrome may use the URL itself as the title until a page supplies one.
  const text = (title ?? "").replace(/[\p{Cc}\p{Cs}\p{Bidi_Control}]/gu, " ").trim();
  if (!text || /:\/\/|[?#]\S+=/u.test(text) || text.toLowerCase().includes(host + "/")) return host;
  return [...text].slice(0, 120).join("");
}

function describeTab(tab, count, now) {
  const host = webHost(tab.url);
  // A discarded page may be unloaded. A pending navigation (including an
  // internal URL) or missing status still prevents reloading it.
  const stable = tab.status === "complete" || (tab.discarded === true && tab.status === "unloaded");
  const loading = !stable || tab.pendingUrl !== undefined || !Number.isInteger(tab.groupId) ||
    [tab.active, tab.pinned, tab.audible, tab.discarded, tab.autoDiscardable]
      .some(flag => typeof flag !== "boolean");
  const inactive = Boolean(host) && !loading && tab.active === false &&
    tab.pinned === false && tab.audible === false && tab.discarded === false;
  // Chrome may report the current time on each read of the active tab.
  const lastAccessed = tab.active === false && Number.isFinite(tab.lastAccessed) &&
    tab.lastAccessed >= 1 && tab.lastAccessed <= now ? Math.trunc(tab.lastAccessed) : null;
  return {
    id: tab.id, title: safeTitle(tab.title, host), host,
    lastAccessed, duplicateOf: null, protection: null, pageRuleId: null,
    active: tab.active === true, pinned: tab.pinned === true,
    audible: tab.audible === true, discarded: tab.discarded === true,
    grouped: tab.groupId !== -1, loading,
    canDiscard: inactive && tab.autoDiscardable === true,
    canClose: inactive && count > 1,
  };
}

// Only profile crosses the port. Addresses for matching and short-lived
// recovery stay in extension memory for at most this connection.
export async function capture(api, connection) {
  const { id, alias, tabsEnabled, navigation } = connection;
  const [all, setting, granted] = await Promise.all([
    api.windows.getAll({ populate: true, windowTypes: ["normal"] }),
    api.proxy.settings.get({ incognito: false }),
    !tabsEnabled || api.permissions.contains(tabPermissions),
  ]);
  check(granted, "permission");
  const normal = all.filter(w => w.type === "normal" && w.incognito === false)
    .sort((a, b) => a.id - b.id);
  check(normal.length <= maxWindows, "limit");
  const now = Date.now();
  const privateState = new Map();
  const ids = new Set();
  const windows = normal.map((w, index) => {
    check(validId(w.id) && normal[index - 1]?.id !== w.id && Array.isArray(w.tabs), "unavailable");
    const tabs = [];
    const byAddress = new Map();
    for (const tab of w.tabs) {
      check(validId(tab.id) && tab.windowId === w.id && tab.incognito === false &&
        !ids.has(tab.id), "unavailable");
      ids.add(tab.id);
      check(ids.size <= maxTabs, "limit");
      if (tabsEnabled) {
        const info = describeTab(tab, w.tabs.length, now);
        const url = info.host ? tab.url : null;
        privateState.set(tab.id, {
          url, pendingUrl: webHost(tab.pendingUrl) ? tab.pendingUrl : null,
          groupId: tab.groupId, autoDiscardable: tab.autoDiscardable,
          generation: connection.generations.get(tab.id) ?? 0,
        });
        if (url) {
          if (!byAddress.has(url)) byAddress.set(url, []);
          byAddress.get(url).push(info);
        }
        tabs.push(info);
      } else {
        privateState.set(tab.id, [w.id, tab.status, tab.active]);
      }
    }
    for (const group of byAddress.values()) {
      if (group.length < 2) continue;
      const first = Math.min(...group.map(tab => tab.id));
      for (const tab of group) tab.duplicateOf = first;
    }
    return { id: w.id, focused: w.focused === true, tabs };
  });
  if (tabsEnabled) await connection.protection.annotate(windows, privateState);
  for (const id of connection.generations.keys()) if (!ids.has(id)) connection.generations.delete(id);
  const profile = { id, alias, revision: 0, tabsEnabled, proxy: describeProxy(setting), windows };
  const snapshot = { profile, privateState, navigation, proxyValue: setting.value };
  stamp(connection, snapshot);
  connection.count = ids.size;
  connection.tabIds = ids;
  return snapshot;
}

// Refresh metadata on an already verified snapshot without taking a second
// (possibly different) reading of the browser between verification and reply.
export function stamp(connection, { profile, privateState, navigation, proxyValue }) {
  const { proxy, windows, tabsEnabled } = profile;
  const organizer = tabsEnabled
    ? { rules: connection.protection.list(), history: connection.recovery.list() }
    : null;
  const key = JSON.stringify([proxy, proxyValue, windows, [...privateState], navigation, organizer]);
  if (key !== connection.key) {
    connection.key = key;
    connection.revision = (connection.revision % 0xffffffff) + 1;
  }
  profile.revision = connection.revision;
  profile.organizer = organizer;
}

function groupable(tab) {
  return tab.host && !tab.grouped && !tab.pinned && !tab.loading && !tab.audible && !tab.discarded;
}

function idle(tab, minutes) {
  return tab.canDiscard && tab.lastAccessed !== null && Date.now() - tab.lastAccessed >= minutes * 60_000;
}

function pageState(snapshot, tab) {
  // Closing the lowest ID can change duplicateOf for all remaining members.
  // Compare their original addresses and tab state, independent of that label.
  const { duplicateOf, ...state } = tab;
  return JSON.stringify([snapshot.privateState.get(tab.id), state]);
}

async function applyBatch(api, connection, snapshot, command, selected, keeper, guard, progress) {
  const { windowId, idleMinutes } = command;
  let completed = 0;
  try {
    for (const tab of selected) {
      guard();
      const changes = connection.changes;
      const current = await capture(api, connection);
      guard();
      check(changes === connection.changes && snapshot.navigation === connection.navigation, "stale");
      if (!completed) check(current.profile.revision === command.revision, "stale");
      const source = current.profile.windows.find(w => w.id === windowId);
      const recheck = original => {
        const live = source?.tabs.find(t => t.id === original.id);
        check(live && pageState(current, live) === pageState(snapshot, original), "stale");
        return live;
      };
      const target = recheck(tab);
      if (keeper) {
        const keep = recheck(keeper);
        check(source.tabs.length > 1 && target.canClose && keep.duplicateOf !== null &&
          target.duplicateOf === keep.duplicateOf, "stale");
        progress.started = true;
        await api.tabs.remove(target.id);
      } else {
        check(idle(target, idleMinutes), "protected");
        progress.started = true;
        const result = await api.tabs.discard(target.id);
        check(result?.discarded === true && result.id === target.id, "verify");
      }
      progress.ids.push(target.id);
      completed++;
    }
  } catch (error) {
    // Permission loss and snapshot limits terminate the whole connection.
    if (completed && !["permission", "limit"].includes(errorCode(error))) check(false, "partial");
    throw error;
  }
}

export async function execute(api, connection, snapshot, command, guard, progress) {
  const { profile } = snapshot;
  const { kind, windowId, tabIds, targetWindowId, name, mode, port, keepTabId, idleMinutes } = command;
  if (kind === "refresh") return;
  check(profile.revision === command.revision, "stale");
  if (kind === "setProxy") return changeProxy(api, snapshot, mode, port);
  if (kind === "newWindow") {
    check(profile.windows.length < maxWindows && connection.count < maxTabs, "unavailable");
    await api.windows.create({ type: "normal", incognito: false, url: "about:blank" });
    return;
  }

  const source = profile.windows.find(w => w.id === windowId);
  check(source, "stale");
  if (kind === "focusWindow") {
    await api.windows.update(source.id, { focused: true });
    return;
  }
  check(profile.tabsEnabled, "blocked");
  const grouping = kind === "groupTabs" || kind === "classifyTabs";
  const batch = kind === "closeDuplicates" || kind === "discardIdle";
  check(Array.isArray(tabIds) && tabIds.length >= (grouping ? 2 : 1) &&
    tabIds.length <= (grouping ? 50 : batch ? 20 : 1) &&
    tabIds.every(validId) && new Set(tabIds).size === tabIds.length);
  check(kind === "closeDuplicates" ? validId(keepTabId) : keepTabId == null);
  check(kind === "discardIdle" ? idleThresholds.includes(idleMinutes) : idleMinutes == null);
  if (grouping) check(validName(name));
  if (batch || kind === "classifyTabs") {
    check(targetWindowId == null && mode == null && port == null);
    check(grouping || name == null);
  }
  const selected = source.tabs.filter(tab => tabIds.includes(tab.id));
  check(selected.length === tabIds.length, "stale");
  const [tab] = selected;
  if (batch || grouping) {
    check(selected.every(t => groupable(t) && (kind === "groupTabs" || !t.active)), "protected");
  }
  if (batch || grouping || kind === "closeTab" || kind === "discardTab") {
    check(selected.every(t => !t.protection), "protected");
  }
  switch (kind) {
    case "activateTab":
      await api.tabs.update(tab.id, { active: true });
      guard();
      await api.windows.update(source.id, { focused: true }).catch(() => check(false, "partial"));
      break;
    case "pinTab":
    case "unpinTab":
      check(tab.host && !tab.grouped && tab.pinned === (kind === "unpinTab"), "protected");
      await api.tabs.update(tab.id, { pinned: !tab.pinned });
      break;
    case "discardTab":
      check(tab.canDiscard, "protected");
      progress.started = true;
      {
        const changed = await api.tabs.discard(tab.id);
        check(changed?.discarded && changed.id === tab.id, "verify");
      }
      progress.ids.push(tab.id);
      break;
    case "closeTab":
      check(tab.canClose, "protected");
      progress.started = true;
      await api.tabs.remove(tab.id);
      progress.ids.push(tab.id);
      break;
    case "closeDuplicates": {
      const keeper = source.tabs.find(t => t.id === keepTabId);
      check(keeper, "stale");
      check(!tabIds.includes(keepTabId) && !keeper.loading && keeper.duplicateOf !== null &&
        selected.every(t => t.canClose && t.duplicateOf === keeper.duplicateOf), "protected");
      return applyBatch(api, connection, snapshot, command, selected, keeper, guard, progress);
    }
    case "discardIdle":
      check(selected.every(t => idle(t, idleMinutes)), "protected");
      return applyBatch(api, connection, snapshot, command, selected, null, guard, progress);
    case "moveTab":
      check(tab.host && !tab.pinned && !tab.grouped && source.tabs.length > 1, "protected");
      check(targetWindowId !== source.id && profile.windows.some(w => w.id === targetWindowId));
      await api.tabs.move(tab.id, { windowId: targetWindowId, index: -1 });
      break;
    case "classifyTabs":
    case "groupTabs": {
      if (kind === "classifyTabs") check(selected.every(t => t.host === tab.host), "protected");
      progress.started = true;
      const group = await api.tabs.group({
        tabIds: selected.map(t => t.id),
        createProperties: { windowId: source.id },
      });
      guard();
      check(Number.isInteger(group) && group !== -1, "partial");
      // A drag into another group leaves grouped=true. Check exact membership
      // before naming and again on the final snapshot, keeping group IDs local.
      const matches = current => {
        const window = current.profile.windows.find(w => w.id === windowId);
        const members = window?.tabs.filter(t => current.privateState.get(t.id)?.groupId === group);
        return members?.length === tabIds.length && members.every(t => tabIds.includes(t.id));
      };
      // Naming may fail after Chrome has already grouped the pages. Keep
      // the original group ID available for a partial, reversible result.
      progress.matches = matches;
      const grouped = await capture(api, connection).catch(error => {
        if (["permission", "limit"].includes(errorCode(error))) throw error;
        check(false, "partial");
      });
      guard();
      check(matches(grouped), "partial");
      const title = name.trim();
      const named = await api.tabGroups.update(group, { title }).catch(() => check(false, "partial"));
      guard();
      check(named?.id === group && named.windowId === windowId && named.title === title, "verify");
      break;
    }
    default:
      check(false);
  }
}
