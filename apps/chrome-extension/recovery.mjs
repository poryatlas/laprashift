import { check, errorCode } from "./profile.mjs";

const historyKey = "organizationHistory";
const historyAge = 7 * 24 * 60 * 60_000;
const ticketAge = 10 * 60_000;
const uuid = /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;
const grouping = kind => kind === "groupTabs" || kind === "classifyTabs";
const closing = kind => kind === "closeTab" || kind === "closeDuplicates";

function validCount(kind, count) {
  if (!Number.isInteger(count)) return false;
  if (grouping(kind)) return count >= 2 && count <= 50;
  if (kind === "closeDuplicates" || kind === "discardIdle") return count >= 1 && count <= 20;
  return (kind === "closeTab" || kind === "discardTab") && count === 1;
}

function validRow(row, now) {
  if (!row || Object.keys(row).length !== 6) return false;
  const { id, at, kind, requested, completed, status } = row;
  const validStatus = status === "done" ? completed === requested :
    ["failed", "unknown"].includes(status) ? completed === 0 :
    ["partial", "restored", "restorePartial", "restoreFailed"].includes(status) && completed > 0;
  return typeof id === "string" && uuid.test(id) &&
    Number.isSafeInteger(at) && at > 0 && at <= now && now - at < historyAge &&
    validCount(kind, requested) && Number.isInteger(completed) && completed <= requested && validStatus;
}

function reopenable(url) {
  if (typeof url !== "string" || !/^https?:\/\/[^/?#@\\\s]+(?:[/?#]|$)/i.test(url) ||
      /[\p{Cc}\p{Cs}\p{Bidi_Control}\\\s]/u.test(url)) return false;
  try {
    const address = new URL(url);
    return Boolean(address.hostname) && !address.username && !address.password;
  } catch {
    return false;
  }
}

function source(snapshot, profileId, windowId) {
  if (snapshot?.profile.tabsEnabled && snapshot.profile.id === profileId) {
    return snapshot.profile.windows.find(w => w.id === windowId);
  }
}

function samePage(snapshot, page) {
  const state = snapshot.privateState.get(page.id);
  return state && state.url === page.url && state.generation === page.generation && !state.pendingUrl;
}

function exactMembers(snapshot, window, groupId, ids) {
  const members = window.tabs.filter(t => snapshot.privateState.get(t.id)?.groupId === groupId);
  return members.length === ids.length && members.every(t => ids.includes(t.id));
}

// An API acknowledgement alone cannot establish which pages changed. Intersect
// the original selection, acknowledged IDs and the result of the final read.
function verified(before, { kind, windowId, tabIds }, completedIds, after) {
  const profileId = before.profile.id;
  const original = source(before, profileId, windowId);
  const current = source(after, profileId, windowId);
  if (!original || !current) return [];
  const pages = [];
  for (const id of tabIds) {
    const tab = original.tabs.find(t => t.id === id);
    if (!tab || tab.protection || !completedIds.includes(id)) continue;
    const { url, generation, groupId } = before.privateState.get(id);
    if (!url) continue;
    const page = { id, url, generation, groupId };
    if (closing(kind)) {
      if (!after.privateState.has(id)) pages.push(page);
      continue;
    }
    const live = current.tabs.find(t => t.id === id);
    if (!live || !samePage(after, page)) continue;
    const group = after.privateState.get(id).groupId;
    if (grouping(kind)) {
      if (groupId === -1 && Number.isInteger(group) && group !== -1) pages.push({ ...page, groupId: group });
    } else if (!tab.discarded && live.discarded && group === groupId) {
      pages.push(page);
    }
  }
  if (grouping(kind) && (pages.length !== tabIds.length ||
      !exactMembers(after, current, pages[0].groupId, tabIds))) return [];
  return pages;
}

export function createRecovery(api, onExpire = () => {}) {
  let rows = [];
  let disposed = false;
  const tickets = new Map();

  function forget(id) {
    clearTimeout(tickets.get(id)?.timer);
    tickets.delete(id);
  }

  function prune() {
    const now = Date.now();
    rows = rows.filter(row => validRow(row, now)).slice(0, 50);
    for (const [id, ticket] of tickets) {
      if (now >= ticket.expiresAt || !rows.some(row => row.id === id)) forget(id);
    }
  }

  async function save() {
    if (disposed) return;
    prune();
    await api.storage.local.set({ [historyKey]: rows.map(row => ({ ...row })) })
      .catch(() => check(false, "storage"));
  }

  async function load(read = task => task()) {
    const data = await read(() => api.storage.local.get([historyKey])).catch(() => check(false, "storage"));
    if (disposed || data[historyKey] === undefined) return;
    const saved = data[historyKey];
    const now = Date.now();
    const unique = new Map();
    if (Array.isArray(saved)) {
      for (const row of saved) {
        if (!validRow(row, now) || unique.has(row.id)) continue;
        const { id, at, kind, requested, completed, status } = row;
        unique.set(id, { id, at, kind, requested, completed, status });
      }
    }
    rows = [...unique.values()].sort((a, b) => b.at - a.at).slice(0, 50);
    if (JSON.stringify(rows) !== JSON.stringify(saved)) await save();
  }

  function list() {
    prune();
    return rows.map(row => ({ ...row, expiresAt: tickets.get(row.id)?.expiresAt ?? null }));
  }

  function dispose() {
    disposed = true;
    rows = [];
    for (const id of tickets.keys()) forget(id);
  }

  async function clear() {
    if (disposed) return;
    await api.storage.local.set({ [historyKey]: [] }).catch(() => check(false, "storage"));
    for (const id of tickets.keys()) forget(id);
    rows = [];
  }

  async function record(before, command, completedIds, after, error) {
    const { kind, tabIds, windowId } = command;
    if (disposed || !Array.isArray(tabIds) || !validCount(kind, tabIds.length) ||
        new Set(tabIds).size !== tabIds.length) return;
    const pages = verified(before, command, completedIds, after);
    const requested = tabIds.length;
    const completed = pages.length;
    const status = completed === requested && !error ? "done" : completed ? "partial" :
      !after || completedIds.length || !error || ["partial", "verify"].includes(error) ? "unknown" : "failed";
    const id = crypto.randomUUID();
    const at = Date.now();
    rows.unshift({ id, at, kind, requested, completed, status });
    const recoverable = closing(kind) ? pages.filter(p => reopenable(p.url)) : pages;
    if (recoverable.length) {
      const timer = setTimeout(() => {
        forget(id);
        onExpire();
      }, ticketAge);
      timer.unref?.();
      tickets.set(id, {
        profileId: before.profile.id, windowId, pages: recoverable, expiresAt: at + ticketAge, timer,
      });
      if (tickets.size > 10) forget(tickets.keys().next().value);
    }
    await save();
  }

  async function restore(id, read, guard, protectedUrl) {
    prune();
    const ticket = tickets.get(id);
    check(ticket, "expired");
    // Consume synchronously, including when the first read or the final write fails.
    forget(id);
    const row = rows.find(r => r.id === id);
    const { profileId, windowId, pages, expiresAt } = ticket;
    function ensureLive() {
      guard();
      const now = Date.now();
      check(!disposed && rows.includes(row) && now >= row.at && now < expiresAt, "expired");
    }
    async function inspect(verifying = false) {
      ensureLive();
      const snapshot = await read(verifying);
      ensureLive();
      const window = source(snapshot, profileId, windowId);
      check(window, "stale");
      return { snapshot, window };
    }
    function checkPage({ snapshot, window }, page) {
      const tab = window.tabs.find(t => t.id === page.id);
      check(tab && samePage(snapshot, page) &&
        snapshot.privateState.get(page.id).groupId === page.groupId, "stale");
      check(!tab.protection && !tab.pinned && !tab.audible, "protected");
      return tab;
    }

    let restored = 0;
    let failure;
    try {
      if (grouping(row.kind)) {
        const current = await inspect();
        const ids = pages.map(p => p.id);
        check(exactMembers(current.snapshot, current.window, pages[0].groupId, ids), "stale");
        for (const page of pages) {
          const tab = checkPage(current, page);
          check(!tab.loading && !tab.discarded, "protected");
        }
        ensureLive();
        await api.tabs.ungroup(ids);
        const { snapshot, window } = await inspect(true);
        restored = pages.filter(p => window.tabs.some(t => t.id === p.id) &&
          samePage(snapshot, p) && snapshot.privateState.get(p.id).groupId === -1).length;
      } else {
        for (const page of pages) {
          ensureLive();
          if (closing(row.kind)) {
            check(await protectedUrl(page.url) === false, "protected");
            const { snapshot } = await inspect();
            check(!snapshot.privateState.has(page.id) && snapshot.privateState.size < 500, "stale");
            ensureLive();
            const created = await api.tabs.create({ windowId, url: page.url, active: false });
            const after = await inspect(true);
            const tab = after.window.tabs.find(t => t.id === created?.id);
            const state = after.snapshot.privateState.get(created?.id);
            check(tab && !tab.active && !snapshot.privateState.has(tab.id) &&
              (state?.pendingUrl ?? state?.url) === page.url, "verify");
          } else {
            const tab = checkPage(await inspect(), page);
            check(!tab.active && tab.discarded && !tab.loading, "stale");
            ensureLive();
            await api.tabs.reload(page.id);
            const { snapshot, window } = await inspect(true);
            const live = window.tabs.find(t => t.id === page.id);
            const state = snapshot.privateState.get(page.id);
            check(live && !live.active && !live.discarded && state?.groupId === page.groupId &&
              (state.pendingUrl ?? state.url) === page.url, "verify");
          }
          restored++;
        }
      }
      check(restored === row.completed, "verify");
    } catch (error) {
      failure = errorCode(error);
    }
    row.status = !failure ? "restored" : restored ? "restorePartial" : "restoreFailed";
    await save();
    if (failure) check(false, restored && !["limit", "permission"].includes(failure) ? "partial" : failure);
  }

  return { load, list, clear, dispose, record, restore };
}
