import {
  capture, check, errorCode, execute, readProxy, recheckProxy, releaseProxy, stamp,
  tabPermissions, validName, validSequence,
} from "./profile.mjs";
import { loadProtection } from "./protection.mjs";
import { createRecovery } from "./recovery.mjs";

const nativeHost = "io.github.poryatlas.laprashift";
const identityKeys = ["profileId", "alias"];
const connectionTimeout = 8000;
const uuid = /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;

export function createBridge(api) {
  let active = null;
  let notice = "";
  let releaseRevision = 0;
  const setupWrites = { tail: Promise.resolve() };
  const proxyWrites = { tail: Promise.resolve() };
  const organizerWrites = { tail: Promise.resolve() };

  // Normal window reads stay on their connection. Keep persistent writes
  // ordered across disconnects and keep proxy changes independent.
  function queue(owner, task) {
    const next = owner.tail.then(task);
    owner.tail = next.catch(() => {});
    return next;
  }

  // The organizer queue runs one operation at a time. Disconnect can stop
  // waiting for its current read, but never skip a tab mutation or a write.
  async function organizerRead(connection, read) {
    check(active === connection, "unavailable");
    const stopped = new Promise(resolve => { connection.cancelRead = resolve; });
    try {
      const result = await Promise.race([read(), stopped]);
      check(active === connection, "unavailable");
      return result;
    } finally {
      connection.cancelRead = null;
    }
  }

  function stop(connection, reason = "") {
    if (!connection || active !== connection) return;
    active = null;
    notice = reason;
    clearTimeout(connection.timeout);
    clearTimeout(connection.throttle);
    connection.cancelSetup?.();
    connection.cancelRead?.();
    connection.key = undefined;
    connection.recovery?.dispose();
    for (const remove of connection.listeners) remove();
    connection.port?.disconnect();
  }

  function requestPublish(connection) {
    if (active !== connection || !connection.ready) return;
    if (connection.publishPending) {
      connection.publishDirty = true;
      return;
    }
    connection.publishPending = true;
    queue(connection, async () => {
      // Changes before the read starts are already covered. Put any follow-up
      // behind commands received while the read was in flight.
      clearTimeout(connection.throttle);
      connection.throttle = null;
      connection.publishDirty = false;
      await publish(connection);
      connection.publishPending = false;
      if (connection.publishDirty) requestPublish(connection);
    }).catch(error => stop(connection, errorCode(error)));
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
        requestPublish(connection);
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
            const current = await organizerRead(connection, () => capture(api, connection));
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
        // Do not hold up offline release if this final read stalls. apply()
        // checks the connection and event counter again just before writing.
        await recheckProxy(api, snapshot);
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
      requestPublish(connection);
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

  async function grantedPermissions() {
    const names = tabPermissions.permissions;
    const enabled = await Promise.all(names.map(name => api.permissions.contains({ permissions: [name] })));
    return names.filter((_, i) => enabled[i]);
  }

  function enforceWindowOnly(connection) {
    const checks = { tail: Promise.resolve() };
    connection.permissionChecks = checks;
    async function revoke() {
      if (active !== connection) return;
      const permissions = await grantedPermissions();
      if (active !== connection || !permissions.length) return;
      const removed = await queue(setupWrites, () =>
        active === connection && api.permissions.remove({ permissions }));
      if (active !== connection) return;
      check(removed && !(await grantedPermissions()).length, "permission");
    }

    // Chrome can finish granting a cancelled popup request after this new
    // session starts. Listen before the first read and serialize later checks.
    const added = api.permissions.onAdded;
    if (added) {
      const onAdded = ({ permissions }) => {
        if (!permissions?.some(name => tabPermissions.permissions.includes(name))) return;
        const timer = setTimeout(() => stop(connection, "permission"), connectionTimeout);
        queue(checks, revoke).catch(() => stop(connection, "permission")).finally(() => clearTimeout(timer));
      };
      added.addListener(onAdded);
      connection.listeners.push(() => added.removeListener(onAdded));
    }
    return queue(checks, revoke);
  }

  async function prepare(connection) {
    // A cancelled read can be abandoned. A permission removal or identity
    // write already issued to Chrome must finish before a new attempt reads it.
    await setupWrites.tail;
    if (active !== connection) return;
    if (!connection.tabsEnabled) {
      await enforceWindowOnly(connection);
      if (active !== connection) return;
    }
    const { profileId } = await api.storage.local.get(identityKeys).catch(() => check(false, "identity"));
    if (active !== connection) return;
    connection.id = uuid.test(profileId) ? profileId : crypto.randomUUID();
    await queue(setupWrites, () => active === connection &&
      api.storage.local.set({ profileId: connection.id, alias: connection.alias }))
      .catch(() => check(false, "identity"));
    if (active !== connection) return;
    if (connection.tabsEnabled) {
      await queue(organizerWrites, async () => {
        if (active !== connection) return;
        const read = task => organizerRead(connection, task);
        connection.protection = await loadProtection(api, read);
        if (active !== connection) return;
        connection.recovery = createRecovery(api, () => requestPublish(connection));
        await connection.recovery.load(read);
      });
    }
    if (active !== connection) return;
    observe(connection);
    return capture(api, connection);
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
    const cancelled = new Promise(resolve => { connection.cancelSetup = resolve; });
    connection.timeout = setTimeout(() => stop(connection, "timeout"), connectionTimeout);
    try {
      const snapshot = await Promise.race([prepare(connection), cancelled]);
      if (active !== connection) return;
      // Grants may have arrived during capture or another revocation. Check
      // the queue again in the same turn that opens the native port.
      const checks = connection.permissionChecks;
      if (checks) {
        let pending;
        do {
          pending = checks.tail;
          await Promise.race([pending, cancelled]);
          if (active !== connection) return;
        } while (pending !== checks.tail);
      }
      connection.cancelSetup = null;
      clearTimeout(connection.timeout);
      const { profile } = snapshot;
      const port = api.runtime.connectNative(nativeHost);
      connection.port = port;
      port.onDisconnect.addListener(() => {
        // Chrome error text can include local paths. Show a generic diagnostic.
        void api.runtime.lastError;
        stop(connection, "offline");
      });
      port.onMessage.addListener(message => receive(connection, message));
      connection.timeout = setTimeout(() => stop(connection, "offline"), connectionTimeout);
      port.postMessage({ type: "snapshot", profile });
      connection.sent = profile.revision;
    } catch (error) {
      stop(connection, errorCode(error));
    }
  }

  // Finish before the next popup poll, even when one source never responds.
  async function statusRead(read) {
    let timer;
    const timeout = new Promise(resolve => { timer = setTimeout(() => resolve(null), 1000); });
    try {
      return await Promise.race([read(), timeout]);
    } catch {
      return null;
    } finally {
      clearTimeout(timer);
    }
  }

  const popupProxy = () => statusRead(() => readProxy(api));

  async function status() {
    const before = releaseRevision;
    const [identity, proxy, permissions] = await Promise.all([
      statusRead(() => api.storage.local.get(identityKeys)),
      popupProxy(),
      statusRead(grantedPermissions),
    ]);
    const granted = permissions?.length === tabPermissions.permissions.length;
    const warning = !proxy ? "verify" : !permissions || (permissions.length && !granted) ? "permission" :
      !identity ? "identity" : "";
    // A poll may have read the old proxy before a clear completed. Only a
    // sample started after that clear can display or retire its confirmation.
    const staleRelease = notice === "released" && before !== releaseRevision;
    if (!staleRelease && notice === "released" && (warning || proxy.control === "ours")) notice = "";
    return {
      alias: active?.alias ?? (identity ? identity.alias ?? "" : null),
      state: active ? (active.ready ? "connected" : "connecting") : "offline",
      tabsEnabled: active?.tabsEnabled ?? (permissions ? granted : null),
      // Selected mode may differ from Chrome's grants during or after a failed change.
      tabAccess: !permissions ? "unknown" : granted ? "granted" : permissions.length ? "partial" : "none",
      proxy, notice: staleRelease ? warning : notice || warning,
    };
  }

  return async function popup(message) {
    try {
      switch (message?.action) {
        case "status": break;
        case "connect": await connect(message); break;
        case "disconnect": stop(active); break;
        case "release": {
          const connection = active;
          await queue(proxyWrites, async () => {
            // Bound only reads. Never abandon an issued clear or let a late
            // preflight continue into a write after the queue moves on.
            const current = await popupProxy();
            check(current, "verify");
            await releaseProxy(api, current, popupProxy);
            if (active === connection) {
              releaseRevision++;
              notice = "released";
            }
          });
          break;
        }
        default: check(false);
      }
      return await status();
    } catch (error) {
      return { error: errorCode(error) };
    }
  };
}
