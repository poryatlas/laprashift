// Per-profile settings. Never send the match fingerprint or address to the port.
import { check } from "./profile.mjs";

const key = "organizationRules";
const limit = 100;
const uuid = /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;

function valid(rule) {
  return rule && typeof rule.id === "string" && uuid.test(rule.id) && typeof rule.host === "string" &&
    /^[a-z0-9.:\[\]_-]{1,253}$/.test(rule.host) && Number.isSafeInteger(rule.at) &&
    rule.at > 0 && rule.at <= 8_640_000_000_000_000 &&
    (rule.scope === "site" ? rule.hash === null :
      rule.scope === "page" && typeof rule.hash === "string" && /^[a-f0-9]{64}$/.test(rule.hash));
}

export async function loadProtection(api, read = task => task()) {
  const saved = await read(() => api.storage.local.get(key)).catch(() => check(false, "storage"));
  const store = saved[key] === undefined ? { salt: crypto.randomUUID(), rules: [] } : saved[key];
  check(typeof store?.salt === "string" && uuid.test(store.salt), "storage");
  const { salt } = store;
  let { rules } = store;
  check(Array.isArray(rules) && rules.length <= limit && rules.every(valid) &&
    new Set(rules.map(r => r.id)).size === rules.length &&
    new Set(rules.map(r => r.scope + ":" + (r.hash ?? r.host))).size === rules.length, "storage");
  rules = rules.map(({ id, at, scope, host, hash }) => ({ id, at, scope, host, hash }));
  // Only hash pages on a matching host. A cache is scoped to one capture.
  async function fingerprint(address) {
    const input = new TextEncoder().encode(salt + "\n" + address);
    const bytes = new Uint8Array(await crypto.subtle.digest("SHA-256", input));
    return [...bytes].map(byte => byte.toString(16).padStart(2, "0")).join("");
  }
  async function match(url) {
    const host = new URL(url).hostname;
    const matches = rules.filter(r => r.host === host);
    const site = matches.some(r => r.scope === "site");
    let pageRuleId = null;
    if (matches.some(r => r.scope === "page")) {
      const hash = await fingerprint(url);
      pageRuleId = matches.find(r => r.hash === hash)?.id ?? null;
    }
    const protection = site ? (pageRuleId ? "both" : "site") : (pageRuleId ? "page" : null);
    return { protection, pageRuleId };
  }
  async function annotate(windows, privateState) {
    if (!rules.length) return;
    const cache = new Map();
    await Promise.all(windows.flatMap(w => w.tabs).map(async tab => {
      const url = privateState.get(tab.id).url;
      if (!url) return;
      if (!cache.has(url)) cache.set(url, match(url));
      Object.assign(tab, await cache.get(url));
    }));
  }
  async function save(next, guard) {
    guard();
    await api.storage.local.set({ [key]: { salt, rules: next } }).catch(() => check(false, "storage"));
    rules = next;
  }
  async function update(snapshot, command, guard) {
    const { kind, entryId, windowId, tabIds } = command;
    if (kind === "removeRule") {
      const next = rules.filter(rule => rule.id !== entryId);
      check(next.length < rules.length, "stale");
      return save(next, guard);
    }
    check(["protectSite", "protectPage"].includes(kind) && tabIds?.length === 1);
    const source = snapshot.profile.windows.find(w => w.id === windowId);
    const tab = source?.tabs.find(t => t.id === tabIds[0]);
    check(tab, "stale");
    check(tab.host && !tab.loading && !tab.discarded, "protected");
    check(rules.length < limit, "full");
    const scope = kind === "protectSite" ? "site" : "page";
    const hash = scope === "page" ? await read(() => fingerprint(snapshot.privateState.get(tab.id).url)) : null;
    check(!rules.some(r => r.scope === scope && r.host === tab.host && r.hash === hash), "protected");
    const rule = { id: crypto.randomUUID(), at: Date.now(), scope, host: tab.host, hash };
    return save([rule, ...rules], guard);
  }
  return {
    list: () => rules.map(({ id, at, scope, host }) => ({ id, at, scope, host })),
    protectedUrl: async url => !!(await read(() => match(url))).protection,
    annotate, update,
  };
}
