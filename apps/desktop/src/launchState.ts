import { computed, inject, reactive, ref, watch, type InjectionKey, type Ref } from 'vue'
import { parsePort, routeName, type Endpoint, type Preferences, type Saved } from './preferences'
import { explain, type Attempt, type Route, type Target } from './session'

interface Draft { mode: 'inherit' | 'manual' | number, text: string, once: boolean, snapshot?: Endpoint }
interface Notice { message: string, error?: boolean, undo?: Saved }
type Change = (command: string, args: Record<string, unknown>) => Promise<boolean>

export function launchKey(target: Target) {
  return target.binding ?? 'selection-' + target.id
}

function fromRoute(value?: Pick<Saved, 'port' | 'endpoint'>): Draft {
  return {
    mode: value?.endpoint ?? (value?.port == null ? 'inherit' : 'manual'),
    text: String(value?.port ?? 10808),
    once: false,
  }
}

// Native selection IDs are short-lived. A temporary route belongs to the
// logical application, including while a different page owns the selection.
export function createLaunchState(
  settings: Ref<Preferences | undefined>, change: Change, busy: Ref<boolean>,
  visible: Ref<boolean>, acting: Ref<boolean>, invalidate: () => void,
) {
  const endpoints = computed(() => settings.value?.endpoints ?? [])
  const drafts = reactive(new Map<string, Draft>())
  const notices = reactive(new Map<string, Notice>())
  const locked = computed(() => busy.value || !visible.value)
  const writable = computed(() => !!settings.value && (!settings.value.warning || settings.value.warning === 'settings_damaged'))
  function clear(key: string) {
    drafts.delete(key)
    notices.delete(key)
  }
  function reset() {
    drafts.clear()
    notices.clear()
  }
  watch(settings, (current, previous) => {
    for (const old of previous?.entries ?? []) {
      const saved = current?.entries.find(item => item.key === old.key)
      if (!saved || old.path !== saved.path) clear(old.key)
      else if (old.port !== saved.port || old.endpoint !== saved.endpoint || old.skydive !== saved.skydive) {
        notices.delete(old.key)
      }
    }
    // Saved routes follow the shared endpoint. Drafts pin the choice the user
    // saw, including across a deletion followed by ID reuse.
    for (const draft of drafts.values()) {
      if (typeof draft.mode === 'number' && !resolveEndpoint(draft)) draft.mode = -1
    }
    for (const [key, note] of notices) {
      if (note.undo?.endpoint != null && !matchesEndpoint(note.undo)) notices.delete(key)
    }
  }, { flush: 'sync' })

  function resolveEndpoint(value: Draft) {
    const item = endpoints.value.find(endpoint => endpoint.id === value.mode)
    const previous = value.snapshot
    return !previous || (item?.name === previous.name && item.port === previous.port) ? item : undefined
  }
  function matchesEndpoint(value: Pick<Saved, 'endpoint' | 'port'> & { routeLabel?: string }) {
    if (value.endpoint == null) return true
    return endpoints.value.some(item => item.id === value.endpoint && item.port === value.port)
      && (!value.routeLabel || routeName(value.port, value.endpoint, endpoints.value) === value.routeLabel)
  }
  function draft(key: string, saved?: Saved) {
    return drafts.get(key) ?? fromRoute(saved)
  }
  function edit(key: string, next: Draft) {
    notices.delete(key)
    const item = endpoints.value.find(endpoint => endpoint.id === next.mode)
    drafts.set(key, { ...next, snapshot: item && { ...item } })
  }
  function route(key: string, saved?: Saved): Route | undefined {
    const value = draft(key, saved)
    if (value.mode === 'inherit') return { port: null, endpoint: null }
    if (value.mode === 'manual') {
      const port = parsePort(value.text)
      return port ? { port, endpoint: null } : undefined
    }
    const endpoint = resolveEndpoint(value)
    if (endpoint) return { port: endpoint.port, endpoint: endpoint.id }
    if (!settings.value && saved?.port && saved.endpoint === value.mode) return { port: saved.port, endpoint: saved.endpoint }
  }
  function pending(key: string, saved?: Saved) {
    const current = drafts.get(key)
    return !!saved && !!current && !current.once
  }
  function label(value: Route) {
    return routeName(value.port, value.endpoint, endpoints.value)
  }
  async function save(key: string, saved: Saved | undefined, target?: Target, attempt?: Attempt, undo?: Saved) {
    if (locked.value || !writable.value || (!saved && !target?.binding)) return
    const value = undo ?? attempt ?? route(key, saved)
    if (!value || !matchesEndpoint(value)) {
      notices.set(key, { error: true, message: explain('endpoint_changed') })
      return
    }
    const skydive = !!(undo ? undo.skydive : target ? target.skydive : saved?.skydive)
    const hostChange = !!saved && !!saved.skydive !== skydive
    const ok = await change(saved ? 'save_route' : 'save_preference', {
      ...(saved ? { key } : { id: target!.id }), port: value.port,
      ...(value.endpoint == null ? {} : { endpointId: value.endpoint }),
      ...(hostChange ? { skydive } : {}),
    })
    if (!ok) {
      notices.set(key, { message: '未能保存，原设置已保留。', error: true, undo })
      return
    }
    clear(key)
    const name = label({ port: value.port, endpoint: value.endpoint ?? null })
    notices.set(key, {
      message: undo ? '已撤销，当前实例不变。' : '已记住' + name + '，当前实例不变。',
      undo: undo ? undefined : saved,
    })
  }
  function submitted(key: string, attempt: Attempt) {
    if (attempt.report.request === 'submitted' || attempt.report.request === 'verified') {
      drafts.delete(key)
    }
  }
  function retry(key: string, saved: Saved | undefined, attempt: Attempt) {
    if (drafts.get(key)?.mode === -1) return
    if (saved && saved.port === attempt.port && (saved.endpoint ?? null) === attempt.endpoint) {
      clear(key)
      return
    }
    // A named endpoint might have changed since the attempt. Keep the
    // attempted number explicit instead of retrying against a different port.
    const next = fromRoute(matchesEndpoint(attempt) ? attempt : { port: attempt.port })
    edit(key, { ...next, once: !!saved })
  }
  return {
    settings, endpoints, notices, locked, writable, acting, visible, invalidate, reset, clear,
    draft, edit, route, pending, label, save, submitted, retry, matchesEndpoint,
  }
}

export const launchStateKey: InjectionKey<ReturnType<typeof createLaunchState>> = Symbol('launchState')
export function useLaunchState() {
  return inject(launchStateKey, () => createLaunchState(
    ref(), async () => false, ref(true), ref(true), ref(false), () => {},
  ), true)
}
