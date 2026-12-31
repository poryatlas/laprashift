import {
  capture, changeProxy, check, errorCode, execute, readProxy, stamp,
  tabPermissions, validName, validSequence,
} from "./profile.mjs";
import { loadProtection } from "./protection.mjs";
import { createRecovery } from "./recovery.mjs";

const nativeHost = "io.github.poryatlas.laprashift";
const identityKeys = ["profileId", "alias"];
const uuid = /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;

export function createBridge(api) {
  let active = null;
  let notice = "";
  const proxyWrites = { tail: Promise.resolve() };
  const organizerWrites = { tail: Promise.resolve() };

  // Normal window reads stay on their connection. Keep persistent writes
  // ordered across disconnects and keep proxy changes independent.
  function queue(owner, task) {
    const next = owner.tail.then(task);
    owner.tail = next.catch(() => {});
    return next;
  }

  function stop(connection, reason = "") {
    if (!connection || active !== connection) return;
    active = null;
    notice = reason;
    clearTimeout(connection.timeout);
    clearTimeout(connection.throttle);
    connection.key = undefined;
    connection.recovery?.dispose();
    for (const remove of connection.listeners) remove();
    connection.port?.disconnect();
  }

  function observe(connection) {
    function watch(event, handler) {
      event.addListener(handler);
      connection.listeners.push(() => event.removeListener(handler));
    }

    function changed() {
      connection.changes++;
      if (connection.throttle) return;
      connection.throttle = setTimeout(() => {
        connection.throttle = null;
        if (active !== connection || !connection.ready) return;
        queue(connection, () => publish(connection)).catch(error => stop(connection, errorCode(error)));
      }, 350);
    }

    for (const event of [
      api.proxy.settings.onChange, api.windows.onCreated, api.windows.onRemoved,
      api.windows.onFocusChanged, api.tabs.onCreated, api.tabs.onRemoved, api.tabs.onMoved,
    ]) watch(event, changed);
    function navigated(id) {
      connection.navigation++;
      if (connection.tabIds.has(id)) connection.generations.set(id, connection.navigation);
    }
    // Moving a tab away and back or reloading the same address invalidates
    // that particular tab's recovery record, even if its ID hasn't changed.
    watch(api.tabs.onActivated, () => { connection.navigation++; changed(); });
    for (const event of [api.tabs.onAttached, api.tabs.onDetached, api.tabs.onReplaced]) {
      watch(event, id => { navigated(id); changed(); });
    }
    watch(api.tabs.onUpdated, (id, info) => {
      // Even a same-URL reload invalidates any command based on the old page.
      if (connection.tabIds.has(id) &&
          (info.status === "loading" || (connection.tabsEnabled &&
            (info.url !== undefined || info.pendingUrl !== undefined)))) {
        navigated(id);
      }
      changed();
    });
    watch(api.permissions.onRemoved, ({ permissions }) => {
      if (connection.tabsEnabled && permissions?.some(p => tabPermissions.permissions.includes(p))) {
        stop(connection, "permission");
      }
    });
  }

  async function publish(connection, request, snapshot) {
    if (active !== connection) return;
    snapshot ??= await capture(api, connection);
    const { profile } = snapshot;
    if (active !== connection || (!request && connection.sent === profile.revision)) return;
    connection.port.postMessage({ type: "snapshot", profile, ...(request ? { request } : {}) });
    connection.sent = profile.revision;
  }

  function organizerAction(connection, snapshot, message, guard) {
    const { kind, entryId, windowId, tabIds } = message;
    check(connection.tabsEnabled, "blocked");
    const adding = kind === "protectPage" || kind === "protectSite";
    check((kind === "removeRule" || kind === "restore") ? uuid.test(entryId) : entryId == null);
    check(adding ? Array.isArray(tabIds) && tabIds.length === 1 :
      windowId == null && (tabIds == null || tabIds.length === 0));
    return queue(organizerWrites, async () => {
      guard();
      if (kind === "clearHistory") return connection.recovery.clear();
      if (kind === "restore") {
        const read = async (verifying = false) => {
          guard();
          // An earlier reopened tab can finish loading during the next
          // preflight. Repeat only the read, never the mutation.
          for (let i = 0; i < 3; i++) {
            const changes = connection.changes;
            const current = await capture(api, connection);
            guard();
            if (verifying || changes === connection.changes) return current;
          }
          check(false, "stale");
        };
        return connection.recovery.restore(entryId, read, guard, connection.protection.protectedUrl);
      }
      const changes = connection.changes;
      await connection.protection.update(snapshot, message, () => {
        guard();
        check(changes === connection.changes, "stale");
      });
    });
  }

  async function command(connection, message) {
    if (active !== connection) return;
    const guard = () => check(active === connection && connection.ready, "unavailable");
    let error;
    let snapshot;
    const progress = { started: false, ids: [] };
    try {
      check(validSequence(message.revision));
      check(message.kind === "refresh" || message.revision === connection.sent, "stale");
      const writing = message.kind === "setProxy";
      const priorWrite = proxyWrites.tail;
      if (writing) {
        await priorWrite;
        guard();
      }
      const changes = connection.changes;
      snapshot = await capture(api, connection);
      const apply = () => {
        guard();
        check(changes === connection.changes || message.kind === "refresh", "stale");
        if (["protectPage", "protectSite", "removeRule", "clearHistory", "restore"].includes(message.kind)) {
          check(snapshot.profile.revision === message.revision, "stale");
          return organizerAction(connection, snapshot, message, guard);
        }
        return execute(api, connection, snapshot, message, guard, progress);
      };
      if (writing) {
        guard();
        // An intervening release invalidates the profile read above, even
        // when Chrome has not delivered the settings change event yet.
        check(priorWrite === proxyWrites.tail, "stale");
        await queue(proxyWrites, apply);
      } else {
        await apply();
      }
    } catch (failure) {
      error = errorCode(failure);
      if (["limit", "permission"].includes(error)) throw failure;
    }
    if (active !== connection) return;
    const after = await capture(api, connection);
    if (active !== connection) return;
    if (progress.matches) {
      if (progress.matches(after)) progress.ids = message.tabIds;
      else error ??= "verify";
    }
    if (progress.started) {
      try {
        await queue(organizerWrites, () => {
          guard();
          return connection.recovery.record(snapshot, message, progress.ids, after, error);
        });
        if (!error) {
          const latest = connection.recovery.list()[0];
          if (latest?.status !== "done") error = latest?.status === "partial" ? "partial" : "verify";
        }
      } catch {
        // A failed history write must never cause a second browser mutation.
        error = "storage";
      }
      if (active !== connection) return;
      stamp(connection, after);
    }
    await publish(connection, message.request, after);
    if (active !== connection) return;
    const result = { type: "result", request: message.request, ok: !error };
    if (error) result.error = error;
    connection.port.postMessage(result);
  }

  function receive(connection, message) {
    if (active !== connection) return;
    if (!connection.ready && message?.type === "ready" && validSequence(message.session)) {
      clearTimeout(connection.timeout);
      connection.ready = true;
      // A change may have arrived while waiting for desktop acknowledgement.
      queue(connection, () => publish(connection)).catch(e => stop(connection, errorCode(e)));
      return;
    }
    if (!connection.ready || message?.type !== "command" || !validSequence(message.request)) {
      stop(connection, "protocol");
      return;
    }
    if (message.kind === "disconnect") {
      stop(connection);
      return;
    }
    queue(connection, () => command(connection, message)).catch(error => stop(connection, errorCode(error)));
  }

  async function connect({ alias, tabsEnabled }) {
    check(!active, "busy");
    check(validName(alias) && typeof tabsEnabled === "boolean", "alias");
    const connection = {
      alias: alias.trim(), tabsEnabled, listeners: [], tabIds: new Set(), tail: Promise.resolve(),
      revision: 0, changes: 0, navigation: 0, generations: new Map(), ready: false,
    };
    active = connection;
    notice = "";
    try {
      const { profileId } = await api.storage.local.get(identityKeys);
      if (active !== connection) return;
      connection.id = uuid.test(profileId) ? profileId : crypto.randomUUID();
      await api.storage.local.set({ profileId: connection.id, alias: connection.alias });
      if (active !== connection) return;
      if (tabsEnabled) {
        await queue(organizerWrites, async () => {
          if (active !== connection) return;
          connection.protection = await loadProtection(api);
          if (active !== connection) return;
          connection.recovery = createRecovery(api, () => {
            if (active === connection && connection.ready) {
              queue(connection, () => publish(connection)).catch(e => stop(connection, errorCode(e)));
            }
          });
          await connection.recovery.load();
        });
      } else {
        const permissions = [];
        for (const name of tabPermissions.permissions) {
          if (await api.permissions.contains({ permissions: [name] })) permissions.push(name);
        }
        if (active !== connection) return;
        if (permissions.length) check(await api.permissions.remove({ permissions }), "permission");
      }
      if (active !== connection) return;
      observe(connection);
      const { profile } = await capture(api, connection);
      if (active !== connection) return;
      const port = api.runtime.connectNative(nativeHost);
      connection.port = port;
      port.onDisconnect.addListener(() => {
        // Chrome error text can include local paths. Show a generic diagnostic.
        void api.runtime.lastError;
        stop(connection, "offline");
      });
      port.onMessage.addListener(message => receive(connection, message));
      connection.timeout = setTimeout(() => stop(connection, "offline"), 8000);
      port.postMessage({ type: "snapshot", profile });
      connection.sent = profile.revision;
    } catch (error) {
      stop(connection, errorCode(error));
    }
  }

  async function status() {
    const [{ alias }, proxy, granted] = await Promise.all([
      api.storage.local.get(identityKeys), readProxy(api), api.permissions.contains(tabPermissions),
    ]);
    if (notice === "released" && proxy.control === "ours") notice = "";
    return {
      alias: active?.alias ?? alias ?? "",
      state: active ? (active.ready ? "connected" : "connecting") : "offline",
      tabsEnabled: active?.tabsEnabled ?? granted,
      proxy, notice,
    };
  }

  return async function popup(message) {
    try {
      switch (message?.action) {
        case "status": break;
        case "connect": await connect(message); break;
        case "disconnect": stop(active); break;
        case "release":
          await queue(proxyWrites, async () => {
            await changeProxy(api, await readProxy(api), "release");
            notice = "released";
          });
          break;
        default: check(false);
      }
      return await status();
    } catch (error) {
      return { error: errorCode(error) };
    }
  };
}
